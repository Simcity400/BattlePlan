use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::{Recorded, TableId, VariantDesignState, VariantStatsRow};
use widget_data::model::{Cell, Column, RowKey, Table};
use widget_data::{Fixed, Text, TextValue, Value};

use crate::designs::UNLISTED;
use crate::organisations::stirred;

pub const STATS: ColumnSpec = ColumnSpec::new(
    "stats",
    CellKind::Text,
    "Compact encoded lanes and stat-cache values for this design (five decimals) from VariantStats and VariantDefinitions.design, or the recording's stat-keyword index on the $stats header row",
)
.label("Stats");

pub const STAT_INDEX_ROW: &str = "$stats";

const COLUMNS: [ColumnSpec; 1] = [STATS];

pub static DESIGN_STATS: Descriptor = Descriptor {
    name: "production.design-stats",
    version: 3,
    title: "Equipment design stats",
    shape: Shape::Table,
    key: "One $stats index row plus one row per country-created equipment design (TAG#slot/variant) holding its packed VariantStats lanes and design stat cache",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, VariantDefinitions or CountryLinks is not complete. A design whose creator has no recorded link or held tag is left out and counted in the population refusal. A value is not recorded, with its reason, when the capture withheld its VariantStats lane, VariantStats is not complete at the hour, or the recording was made before every design's stat cache was recorded, which it says; stat names come from the recording's executable stat table, and every stat is refused by name while that table is withheld",
};

const FIRST: usize = HOLDER_TABLES.len();
const DEFINITIONS: usize = FIRST;
const LINKS: usize = FIRST + 1;
const STATS_INPUT: usize = FIRST + 2;

const BUILD_COST: u32 = VariantStatsRow::LANE_STATS[VariantStatsRow::BUILD_COST_IC];
const DEFINITION_FIELDS: [&str; 2] = ["creator_link", "design"];
const LINK_FIELDS: [&str; 1] = ["canonical_slot"];
const LANE_FIELDS: [&str; 10] = [
    "values[0]",
    "values[1]",
    "values[2]",
    "values[3]",
    "values[4]",
    "values[5]",
    "values[6]",
    "values[7]",
    "values[8]",
    "values[9]",
];

const INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::VariantDefinitions, columns: &DEFINITION_FIELDS, keyed: true },
    Input { table: TableId::CountryLinks, columns: &LINK_FIELDS, keyed: true },
    Input { table: TableId::VariantStats, columns: &LANE_FIELDS, keyed: true },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &DESIGN_STATS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(DesignStats::new(Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const UNPLACED: &str = "Some equipment designs' stats could not be placed on a country at this hour";
const NO_CACHE: &str = "This design's stats were not recorded";
const EVERY_STAT: &str = "every stat of every design";
const WITHHELD: &str = "This stat was not recorded because it could not be checked against the game's own figure";
const NO_STATS_ROW: &str = "This design's stats were not recorded at this hour";
const UNREADABLE: &str = "This design could not be read from the recording";
const NOT_READ: &str = "The equipment designs were not read at this hour";
const NOT_A_STAT: &str = "This design's equipment has no such stat";

fn lane_pos(stat: u32) -> Option<usize> {
    VariantStatsRow::LANE_STATS.iter().position(|&lane| lane == stat)
}

fn fixed_with(raw: i64) -> Value {
    Fixed::from_i64(raw, 5)
        .map_or_else(|_| Value::NotRecorded(reason("The value is too large to show")), Value::known)
}

fn table_columns() -> Vec<Column> {
    COLUMNS.iter().map(|spec| Column::new(spec.key, spec.label)).collect()
}

fn cell_text(s: &str) -> Cell {
    Text::new(s).map_or(Cell::Empty, |t| Cell::Text(TextValue::Known(t)))
}

fn sanitize_single_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

fn write_hex_bytes(out: &mut String, bytes: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut len = bytes.len();
    while len > 0 && bytes[len - 1] == 0 {
        len -= 1;
    }
    for &b in &bytes[..len] {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn hex_bit_set(hex: &str, bit: usize) -> bool {
    let byte_idx = bit >> 3;
    let bytes = hex.as_bytes();
    let offset = byte_idx.saturating_mul(2);
    if offset + 1 >= bytes.len() {
        return false;
    }
    let (Some(hi), Some(lo)) = (hex_nibble(bytes[offset]), hex_nibble(bytes[offset + 1])) else {
        return false;
    };
    let val = (hi << 4) | lo;
    (val & (1u8 << (bit & 7))) != 0
}

pub struct StatIndex<'a> {
    by_keyword: HashMap<&'a str, usize>,
    count: usize,
}

impl<'a> StatIndex<'a> {
    pub fn from_table(table: &'a Table) -> Option<Self> {
        let col = table.column(STATS.key)?;
        let row = table.position(&RowKey::from(STAT_INDEX_ROW))?;
        let text = table.cell(row, col).text()?.text()?;
        let mut by_keyword = HashMap::new();
        let mut count = 0usize;
        if text.as_str() != "-" {
            for (idx, line) in text.as_str().split('\n').enumerate() {
                count = idx + 1;
                if let Some(keyword) = line.strip_prefix("K:") {
                    by_keyword.insert(keyword, idx);
                }
            }
        }
        Some(Self { by_keyword, count })
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn index_of(&self, keyword: &str) -> Option<usize> {
        self.by_keyword.get(keyword).copied()
    }
}

enum DecodedLanes<'a> {
    Ok([Option<i64>; 10]),
    NoRow,
    Refused(&'a str),
}

enum DecodedCache<'a> {
    Recorded { zero_hex: &'a str, nonzero: Vec<(usize, i64)> },
    MadeBefore,
    Unreadable,
    NoDesignState,
}

pub struct DesignStatRow<'a> {
    lanes: DecodedLanes<'a>,
    cache: DecodedCache<'a>,
}

impl<'a> DesignStatRow<'a> {
    pub fn parse(payload: &'a str) -> Option<Self> {
        let (lanes_str, cache_str) = payload.rsplit_once('|')?;
        let lanes = if let Some(rest) = lanes_str.strip_prefix('O') {
            let mut vals = [None; 10];
            let mut it = rest.split(',');
            for slot in &mut vals {
                let tok = it.next()?;
                *slot = if tok == "w" {
                    None
                } else if tok.is_empty() {
                    Some(0)
                } else {
                    Some(tok.parse::<i64>().ok()?)
                };
            }
            DecodedLanes::Ok(vals)
        } else if lanes_str == "N" {
            DecodedLanes::NoRow
        } else if let Some(why) = lanes_str.strip_prefix('R') {
            DecodedLanes::Refused(why)
        } else {
            return None;
        };

        let cache = if let Some(rest) = cache_str.strip_prefix('C') {
            let (zero_hex, nz_str) = rest.split_once(';')?;
            let mut nonzero = Vec::new();
            if !nz_str.is_empty() {
                for pair in nz_str.split(',') {
                    let (idx_s, raw_s) = pair.split_once(':')?;
                    nonzero.push((idx_s.parse::<usize>().ok()?, raw_s.parse::<i64>().ok()?));
                }
            }
            DecodedCache::Recorded { zero_hex, nonzero }
        } else if cache_str == "M" {
            DecodedCache::MadeBefore
        } else if cache_str == "U" {
            DecodedCache::Unreadable
        } else if cache_str == "D" {
            DecodedCache::NoDesignState
        } else {
            return None;
        };

        Some(Self { lanes, cache })
    }

    pub fn from_table(table: &'a Table, stats_col: usize, design: &str) -> Option<Self> {
        let row = table.position(&RowKey::from(design))?;
        let text = table.cell(row, stats_col).text()?.text()?;
        Self::parse(text.as_str())
    }

    pub fn value(&self, index: &StatIndex<'_>, keyword: &str) -> Value {
        let Some(stat_idx) = index.index_of(keyword) else {
            return Value::NotApplicable(reason(NOT_A_STAT));
        };
        let stat = stat_idx as u32;
        if let Some(lane) = lane_pos(stat) {
            return match self.lanes {
                DecodedLanes::Refused(why) => Value::NotRecorded(reason(why)),
                DecodedLanes::NoRow => Value::NotRecorded(reason(NO_STATS_ROW)),
                DecodedLanes::Ok(vals) => match vals[lane] {
                    None => Value::NotRecorded(reason(WITHHELD)),
                    Some(0) if stat != BUILD_COST => Value::NotApplicable(reason(UNLISTED)),
                    Some(raw) => fixed_with(raw),
                },
            };
        }
        match &self.cache {
            DecodedCache::MadeBefore => Value::NotRecorded(reason(&widget_data::missing::made_before(EVERY_STAT))),
            DecodedCache::Unreadable => Value::NotRecorded(reason(UNREADABLE)),
            DecodedCache::NoDesignState => Value::NotRecorded(reason(&format!("{NO_CACHE}: its design state was not recorded at this hour"))),
            DecodedCache::Recorded { zero_hex, nonzero } => {
                if let Ok(pos) = nonzero.binary_search_by_key(&stat_idx, |&(i, _)| i) {
                    fixed_with(nonzero[pos].1)
                } else if hex_bit_set(zero_hex, stat_idx) {
                    Value::NotApplicable(reason(UNLISTED))
                } else {
                    Value::NotRecorded(reason(NO_CACHE))
                }
            }
        }
    }
}

pub fn has_stats(table: &Table, design: &str) -> bool {
    table.position(&RowKey::from(design)).is_some()
}

pub fn stat_value(table: &Table, design: &str, keyword: &str) -> Value {
    let (Some(col), Some(index)) = (table.column(STATS.key), StatIndex::from_table(table)) else {
        return Value::NotRecorded(reason(NOT_READ));
    };
    let Some(row) = DesignStatRow::from_table(table, col, design) else {
        return Value::NotRecorded(reason(NOT_READ));
    };
    row.value(&index, keyword)
}

struct StatMeta {
    index_cell: Cell,
    stat_count: usize,
}

impl StatMeta {
    fn build(definitions: &Definitions) -> Self {
        let mut lines = String::new();
        let mut count = 0usize;
        for (idx, stat) in definitions.equipment_stats().enumerate() {
            if idx > 0 {
                lines.push('\n');
            }
            count = idx + 1;
            match stat {
                Ok(Some(stat)) => {
                    lines.push_str("K:");
                    lines.push_str(&stat.keyword);
                }
                Ok(None) => lines.push('N'),
                Err(why) => {
                    lines.push_str("E:");
                    lines.push_str(&sanitize_single_line(&why));
                }
            }
        }
        if count == 0 {
            lines.push('-');
        }
        Self { index_cell: cell_text(&lines), stat_count: count }
    }
}

struct EncodeScratch {
    buf: String,
    cache_vals: Vec<Option<i64>>,
    touched: Vec<usize>,
    zero_bits: Vec<u8>,
}

impl EncodeScratch {
    fn new(stat_count: usize) -> Self {
        Self {
            buf: String::with_capacity(256),
            cache_vals: vec![None; stat_count],
            touched: Vec::with_capacity(stat_count),
            zero_bits: vec![0u8; stat_count.div_ceil(8)],
        }
    }

    fn encode(
        &mut self,
        definitions: &In<'_>,
        design_col: usize,
        def_slot: u32,
        stats: &In<'_>,
        lane_cols: &[usize; 10],
        stats_refusal: Option<&str>,
        variant: u64,
        stat_count: usize,
    ) -> Cell {
        self.buf.clear();
        if let Some(why) = stats_refusal {
            self.buf.push('R');
            self.buf.push_str(why);
        } else if let Some(slot) = stats.find(u128::from(variant)) {
            self.buf.push('O');
            for (lane, &col) in lane_cols.iter().enumerate() {
                if lane > 0 {
                    self.buf.push(',');
                }
                match stats.number(col, slot) {
                    None => self.buf.push('w'),
                    Some(0) => {}
                    Some(raw) => {
                        let _ = write!(self.buf, "{raw}");
                    }
                }
            }
        } else {
            self.buf.push('N');
        }

        self.buf.push('|');

        match definitions.opaque::<Recorded<VariantDesignState>>(design_col, def_slot) {
            Some(Ok(Recorded::Value(state))) if !state.stat_cache.is_empty() => {
                self.buf.push('C');
                self.touched.clear();
                for entry in &state.stat_cache {
                    let idx = entry.index as usize;
                    if idx < stat_count && lane_pos(entry.index).is_none() {
                        if self.cache_vals[idx].is_none() {
                            self.touched.push(idx);
                        }
                        self.cache_vals[idx] = Some(entry.value);
                    }
                }
                self.touched.sort_unstable();
                self.zero_bits.fill(0);
                let mut has_nz = false;
                for &idx in &self.touched {
                    if self.cache_vals[idx] == Some(0) {
                        self.zero_bits[idx >> 3] |= 1u8 << (idx & 7);
                    } else {
                        has_nz = true;
                    }
                }
                write_hex_bytes(&mut self.buf, &self.zero_bits);
                self.buf.push(';');
                if has_nz {
                    let mut first = true;
                    for &idx in &self.touched {
                        if let Some(raw) = self.cache_vals[idx]
                            && raw != 0
                        {
                            if !first {
                                self.buf.push(',');
                            }
                            first = false;
                            let _ = write!(self.buf, "{idx}:{raw}");
                        }
                    }
                }
                for &idx in &self.touched {
                    self.cache_vals[idx] = None;
                }
            }
            Some(Ok(Recorded::Value(_))) => self.buf.push('M'),
            Some(Err(_)) => self.buf.push('U'),
            Some(Ok(Recorded::NotRecorded)) | None => self.buf.push('D'),
        }

        cell_text(&self.buf)
    }
}

fn linked_slot(links: &In<'_>, link_col: usize, raw: u32) -> Option<u32> {
    links.find(u128::from(raw)).and_then(|slot| links.number(link_col, slot)).and_then(|slot| u32::try_from(slot).ok())
}

fn hash_mix(h1: &mut u64, h2: &mut u64, v: u64) {
    *h1 = h1.rotate_left(5).wrapping_add(v).wrapping_mul(0x517cc1b727220a95);
    *h2 = h2.wrapping_mul(0x9e3779b97f4a7c15) ^ v.rotate_right(13);
}

fn hash_bytes_128(h1: &mut u64, h2: &mut u64, bytes: &[u8]) {
    hash_mix(h1, h2, bytes.len() as u64);
    let mut chunks = bytes.chunks_exact(8);
    for chunk in &mut chunks {
        hash_mix(h1, h2, u64::from_le_bytes(chunk.try_into().unwrap()));
    }
    let rem = chunks.remainder();
    if !rem.is_empty() {
        let mut tail = [0u8; 8];
        tail[..rem.len()].copy_from_slice(rem);
        hash_mix(h1, h2, u64::from_le_bytes(tail));
    }
}

fn row_signature(
    country_slot: u32,
    country_key: &str,
    definitions: &In<'_>,
    design_col: usize,
    def_slot: u32,
    stats: &In<'_>,
    lane_cols: &[usize; 10],
    stats_complete: bool,
    variant: u64,
) -> u128 {
    let (mut h1, mut h2) = (0x243f6a8885a308d3u64, 0x13198a2e03707344u64);
    hash_mix(&mut h1, &mut h2, u64::from(country_slot));
    hash_bytes_128(&mut h1, &mut h2, country_key.as_bytes());
    if stats_complete {
        if let Some(slot) = stats.find(u128::from(variant)) {
            hash_mix(&mut h1, &mut h2, 1);
            for &col in lane_cols {
                match stats.number(col, slot) {
                    None => hash_mix(&mut h1, &mut h2, 0xfeed_face_dead_beef),
                    Some(raw) => {
                        hash_mix(&mut h1, &mut h2, 2);
                        hash_mix(&mut h1, &mut h2, raw as u64);
                    }
                }
            }
        } else {
            hash_mix(&mut h1, &mut h2, 3);
        }
    } else {
        hash_mix(&mut h1, &mut h2, 4);
    }
    match definitions.text(design_col, def_slot) {
        Some(bytes) => {
            hash_mix(&mut h1, &mut h2, 5);
            hash_bytes_128(&mut h1, &mut h2, bytes);
        }
        None => hash_mix(&mut h1, &mut h2, 6),
    }
    (u128::from(h1) << 64) | u128::from(h2)
}

pub struct DesignStats {
    definitions: Arc<Definitions>,
    meta: Option<StatMeta>,
    creator_col: usize,
    design_col: usize,
    link_col: usize,
    lane_cols: [usize; 10],
    variant_owner: HashMap<u64, u32>,
    row_sigs: HashMap<u64, (u32, u128)>,
    unplaced: BTreeSet<u64>,
    last_stats_refusal: Option<String>,
    shown: Shown<(u8, u32, u64)>,
    refused: bool,
}

impl DesignStats {
    fn new(definitions: Arc<Definitions>) -> Self {
        Self {
            definitions,
            meta: None,
            creator_col: fold::column(TableId::VariantDefinitions, "creator_link"),
            design_col: fold::column(TableId::VariantDefinitions, "design"),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            lane_cols: LANE_FIELDS.map(|field| fold::column(TableId::VariantStats, field)),
            variant_owner: HashMap::new(),
            row_sigs: HashMap::new(),
            unplaced: BTreeSet::new(),
            last_stats_refusal: None,
            shown: Shown::full(table_columns()),
            refused: true,
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.variant_owner.clear();
        self.row_sigs.clear();
        self.unplaced.clear();
        self.last_stats_refusal = None;
        self.refused = true;
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let links = at.input(LINKS);
        let stats = at.input(STATS_INPUT);
        let had_meta = self.meta.is_some();
        if !had_meta {
            self.meta = Some(StatMeta::build(&self.definitions));
        }
        let meta = self.meta.as_ref().expect("stat meta initialised");
        let stat_count = meta.stat_count;
        let stats_complete = stats.complete();
        let stats_refusal = (!stats_complete).then(|| sanitize_single_line(&stats.refusal()));
        let can_diff = had_meta && !self.row_sigs.is_empty() && stats_refusal == self.last_stats_refusal;
        self.last_stats_refusal = stats_refusal.clone();

        let mut ordered: Vec<(u32, u64, u32)> = Vec::new();
        self.unplaced.clear();
        self.variant_owner.clear();
        for (slot_row, key) in definitions.rows() {
            let variant = key as u64;
            let creator = definitions.number(self.creator_col, slot_row).unwrap_or(0) as u32;
            if creator == 0 {
                continue;
            }
            let Some(country_slot) = linked_slot(&links, self.link_col, creator) else {
                self.unplaced.insert(variant);
                continue;
            };
            if holders.country(country_slot).is_none() {
                self.unplaced.insert(variant);
                continue;
            }
            self.variant_owner.insert(variant, country_slot);
            ordered.push((country_slot, variant, slot_row));
        }

        let design_col = self.design_col;
        let lane_cols = &self.lane_cols;
        let stats_refusal_ref = stats_refusal.as_deref();

        if can_diff {
            let mut old_sigs = std::mem::take(&mut self.row_sigs);
            let mut new_sigs = HashMap::with_capacity(ordered.len());
            let mut dirty: Vec<(Option<u32>, u32, u64, u32)> = Vec::new();
            for &(country_slot, variant, slot_row) in &ordered {
                let Some(country) = holders.country(country_slot) else { continue };
                let sig = row_signature(country_slot, country.key.as_str(), &definitions, design_col, slot_row, &stats, lane_cols, stats_complete, variant);
                new_sigs.insert(variant, (country_slot, sig));
                match old_sigs.remove(&variant) {
                    Some((old_slot, old_sig)) if old_slot == country_slot && old_sig == sig => {}
                    Some((old_slot, _)) => dirty.push((Some(old_slot), country_slot, variant, slot_row)),
                    None => dirty.push((None, country_slot, variant, slot_row)),
                }
            }
            if dirty.len().saturating_mul(2) < ordered.len().max(64) {
                for (gone_variant, (old_slot, _)) in old_sigs {
                    self.shown.remove((1, old_slot, gone_variant));
                }
                let mut scratch = EncodeScratch::new(stat_count);
                let mut key_buf = String::with_capacity(32);
                for (old_slot, country_slot, variant, slot_row) in dirty {
                    if let Some(old_slot) = old_slot
                        && old_slot != country_slot
                    {
                        self.shown.remove((1, old_slot, variant));
                    }
                    let Some(country) = holders.country(country_slot) else { continue };
                    let cell = scratch.encode(&definitions, design_col, slot_row, &stats, lane_cols, stats_refusal_ref, variant, stat_count);
                    key_buf.clear();
                    key_buf.push_str(country.key.as_str());
                    key_buf.push('/');
                    let _ = write!(key_buf, "{variant}");
                    self.shown.set((1, country_slot, variant), RowKey::new(key_buf.as_str()), vec![cell]);
                }
                self.row_sigs = new_sigs;
                self.update_population(holders);
                return;
            }
            self.row_sigs = new_sigs;
        } else {
            self.row_sigs.clear();
            self.row_sigs.reserve(ordered.len());
            for &(country_slot, variant, slot_row) in &ordered {
                if let Some(country) = holders.country(country_slot) {
                    let sig = row_signature(country_slot, country.key.as_str(), &definitions, design_col, slot_row, &stats, lane_cols, stats_complete, variant);
                    self.row_sigs.insert(variant, (country_slot, sig));
                }
            }
        }

        ordered.sort_unstable_by_key(|&(country_slot, variant, _)| (country_slot, variant));

        let mut rows: Vec<((u8, u32, u64), RowKey, Vec<Cell>)> = Vec::with_capacity(ordered.len() + 1);
        rows.push(((0, 0, 0), RowKey::from(STAT_INDEX_ROW), vec![meta.index_cell.clone()]));
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
        if ordered.len() >= 512 && workers > 1 {
            let chunk_size = ordered.len().div_ceil(workers);
            let parts: Vec<Vec<((u8, u32, u64), RowKey, Vec<Cell>)>> = std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(workers);
                for chunk in ordered.chunks(chunk_size) {
                    handles.push(scope.spawn(move || {
                        let mut scratch = EncodeScratch::new(stat_count);
                        let mut key_buf = String::with_capacity(32);
                        let mut local = Vec::with_capacity(chunk.len());
                        for &(country_slot, variant, slot_row) in chunk {
                            let Some(country) = holders.country(country_slot) else { continue };
                            let cell = scratch.encode(
                                &definitions,
                                design_col,
                                slot_row,
                                &stats,
                                lane_cols,
                                stats_refusal_ref,
                                variant,
                                stat_count,
                            );
                            key_buf.clear();
                            key_buf.push_str(country.key.as_str());
                            key_buf.push('/');
                            let _ = write!(key_buf, "{variant}");
                            local.push(((1, country_slot, variant), RowKey::new(key_buf.as_str()), vec![cell]));
                        }
                        local
                    }));
                }
                handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
            });
            for part in parts {
                rows.extend(part);
            }
        } else {
            let mut scratch = EncodeScratch::new(stat_count);
            for (country_slot, variant, slot_row) in ordered {
                let Some(country) = holders.country(country_slot) else { continue };
                let cell = scratch.encode(
                    &definitions,
                    design_col,
                    slot_row,
                    &stats,
                    lane_cols,
                    stats_refusal_ref,
                    variant,
                    stat_count,
                );
                rows.push(((1, country_slot, variant), RowKey::new(format!("{}/{variant}", country.key.as_str())), vec![cell]));
            }
        }
        self.shown.clear();
        self.shown.set_sorted(rows);
        self.update_population(holders);
    }

    fn update_variants(&mut self, at: &Hour<'_>, dirty: &BTreeSet<u64>) {
        let holders = at.holders();
        let definitions = at.input(DEFINITIONS);
        let links = at.input(LINKS);
        let stats = at.input(STATS_INPUT);
        if self.meta.is_none() {
            self.meta = Some(StatMeta::build(&self.definitions));
        }
        let stat_count = self.meta.as_ref().expect("stat meta initialised").stat_count;
        let stats_refusal = (!stats.complete()).then(|| sanitize_single_line(&stats.refusal()));
        let mut scratch = EncodeScratch::new(stat_count);

        for &variant in dirty {
            self.unplaced.remove(&variant);
            let placed = definitions.find(u128::from(variant)).and_then(|slot_row| {
                let creator = definitions.number(self.creator_col, slot_row).unwrap_or(0) as u32;
                if creator == 0 {
                    return Some(None);
                }
                match linked_slot(&links, self.link_col, creator) {
                    Some(country_slot) if holders.country(country_slot).is_some() => Some(Some((country_slot, slot_row))),
                    _ => {
                        self.unplaced.insert(variant);
                        Some(None)
                    }
                }
            });
            match placed.flatten() {
                Some((country_slot, slot_row)) => {
                    if let Some(&old_slot) = self.variant_owner.get(&variant)
                        && old_slot != country_slot
                    {
                        self.shown.remove((1, old_slot, variant));
                    }
                    self.variant_owner.insert(variant, country_slot);
                    let Some(country) = holders.country(country_slot) else { continue };
                    let sig = row_signature(country_slot, country.key.as_str(), &definitions, self.design_col, slot_row, &stats, &self.lane_cols, stats.complete(), variant);
                    self.row_sigs.insert(variant, (country_slot, sig));
                    let cell = scratch.encode(
                        &definitions,
                        self.design_col,
                        slot_row,
                        &stats,
                        &self.lane_cols,
                        stats_refusal.as_deref(),
                        variant,
                        stat_count,
                    );
                    self.shown.set((1, country_slot, variant), RowKey::new(format!("{}/{variant}", country.key.as_str())), vec![cell]);
                }
                None => {
                    self.row_sigs.remove(&variant);
                    if let Some(old_slot) = self.variant_owner.remove(&variant) {
                        self.shown.remove((1, old_slot, variant));
                    }
                }
            }
        }
        self.update_population(holders);
    }

    fn update_population(&mut self, holders: &dataset::fold::Holders) {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
    }
}

impl Fold for DesignStats {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse(&why);
        }
        for input in [DEFINITIONS, LINKS] {
            let read = at.input(input);
            if !read.complete() {
                let why = read.refusal();
                return self.refuse(&why);
            }
        }
        let definitions = at.input(DEFINITIONS);
        let links = at.input(LINKS);
        let stats = at.input(STATS_INPUT);
        let stats_refusal = (!stats.complete()).then(|| sanitize_single_line(&stats.refusal()));
        let full = self.refused
            || at.fresh
            || holders.whole()
            || definitions.whole
            || definitions.moved
            || stats.whole
            || stats.moved
            || stirred(&links)
            || stats_refusal != self.last_stats_refusal;
        if full {
            if self.refused {
                self.shown.refuse(None);
                self.refused = false;
            }
            return self.rebuild(at);
        }
        let mut dirty: BTreeSet<u64> = BTreeSet::new();
        if !holders.changed().is_empty() {
            let changed_slots = holders.changed();
            for (&variant, &owner) in &self.variant_owner {
                if changed_slots.contains(&owner) {
                    dirty.insert(variant);
                }
            }
            dirty.extend(self.unplaced.iter().copied());
        }
        for input in [&definitions, &stats] {
            if !input.quiet() {
                dirty.extend(input.touched().into_iter().map(|(_, k)| k as u64));
                dirty.extend(input.deleted().iter().map(|&(_, k)| k as u64));
            }
        }
        if dirty.is_empty() {
            return;
        }
        if dirty.len().saturating_mul(8) >= self.variant_owner.len().max(32) {
            return self.rebuild(at);
        }
        self.update_variants(at, &dirty);
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.shown.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }

    fn retained_bytes(&self) -> usize {
        self.shown
            .memory_bytes()
            .saturating_add(self.variant_owner.capacity().saturating_mul(std::mem::size_of::<u64>() + std::mem::size_of::<u32>() + 1))
            .saturating_add(self.unplaced.len().saturating_mul(std::mem::size_of::<u64>()))
    }

    fn pure_snapshot(&self) -> bool {
        true
    }

    fn direct_snapshot(&self) -> bool {
        true
    }
}
