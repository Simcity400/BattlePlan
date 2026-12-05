use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dataset::level::{LEVELS, LevelBuilder, level_span};
use dataset::log::{Birth, IndexBuilder, LogOut};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::{HistoryOut, SeriesOut};
use dataset::{CellKind, ColumnSpec, Descriptor, Instance, Kind, Level, Manifest, Recording, Registration, Reported, State, StateCodec};
use timeline::{Cache, Span};
use views::{Family, OptionKind, OptionValue, Options, View};
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Fixed, Text, TextValue, Value};

pub const ABSENT: &str = "The synthetic recording holds no row for this country at this hour.";
pub const GAP_REASON: &str = "No synthetic session was recorded during this gap.";
pub const WITHHELD_REASON: &str = "Synthetic withholding test for declared view coverage.";
pub const UNNAMED: &str = "The synthetic recording gives no name.";

#[derive(Clone, Debug)]
pub struct FixtureConfig {
    pub countries: u32,
    pub hours: u32,
    pub table_rows: u32,
    pub quiet_stride: i32,
    pub one_change_hours: Vec<i32>,
    pub dense_stride: i32,
    pub gap: Option<(i32, i32)>,
    pub reused_slot: Option<(u32, i32)>,
    pub long_labels: bool,
    pub withheld: Vec<String>,
}

impl FixtureConfig {
    pub fn mod_default(countries: u32, hours: u32) -> Self {
        Self {
            countries,
            hours,
            table_rows: countries,
            quiet_stride: 4,
            one_change_hours: vec![241, 264, 288, 312, 336],
            dense_stride: 168,
            gap: (hours > 1_300).then_some((1_200, 1_205)),
            reused_slot: (countries > 6 && hours > 100).then_some((5, 60)),
            long_labels: true,
            withheld: Vec::new(),
        }
    }
}

pub struct BuiltFixture {
    dir: PathBuf,
    pub cache: Cache,
    pub recording: Recording,
    pub span: Span,
}

impl Drop for BuiltFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn scratch_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("bp-perf-{tag}-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create perf scratch dir");
    path
}

fn tag_for(slot: u32) -> String {
    format!("K{slot:03}")
}

fn label_for(slot: u32, long_labels: bool) -> String {
    if long_labels {
        match slot {
            11 => return "V\u{0061}\u{0301}ldr\u{0065}\u{0308}s Federated Archipelagic Commonwealth of Northern Provinces".to_owned(),
            23 => return "K\u{0065}\u{0302}spr\u{0061}\u{0304}is Maritime Directorate and Outer Territories".to_owned(),
            31 => return "B\u{0065}\u{0301}ls\u{0065}\u{0300}n Industrial League of Free Cantons".to_owned(),
            _ => {}
        }
    }
    const PARTS: [&str; 12] = ["Val", "Bel", "Sen", "Dra", "Kes", "Zel", "Pra", "Ost", "Mar", "Vik", "Dor", "Tal"];
    let a = PARTS[(slot as usize) % PARTS.len()];
    let b = PARTS[((slot as usize) / PARTS.len() + 3) % PARTS.len()];
    format!("{a}{b} {slot:03}")
}

fn known_text(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(dataset::rows::reason(UNNAMED)), TextValue::Known)
}

fn known_val(raw: i64, decimals: u8) -> Cell {
    let val = Fixed::new(i128::from(raw), decimals).map_or_else(|_| Value::NotRecorded(dataset::rows::reason(UNNAMED)), Value::known);
    Cell::Value(val)
}

fn in_gap(cfg: &FixtureConfig, hour: i32) -> bool {
    cfg.gap.is_some_and(|(a, z)| (a..=z).contains(&hour))
}

fn hour_mode(cfg: &FixtureConfig, hour: i32, first: i32) -> ChangeKind {
    if hour == first {
        return ChangeKind::Seed;
    }
    if in_gap(cfg, hour) {
        return ChangeKind::Gap;
    }
    if cfg.gap.is_some_and(|(_, z)| hour == z + 1) {
        return ChangeKind::Dense;
    }
    if cfg.one_change_hours.contains(&hour) {
        return ChangeKind::OneRow;
    }
    let day = hour.div_euclid(24);
    if cfg.quiet_stride > 0 && day.rem_euclid(cfg.quiet_stride) == 1 {
        return ChangeKind::Quiet;
    }
    if cfg.dense_stride > 0 && hour.rem_euclid(cfg.dense_stride) == 0 {
        return ChangeKind::Dense;
    }
    if hour.rem_euclid(24) == 0 {
        return ChangeKind::Sparse;
    }
    ChangeKind::Quiet
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChangeKind {
    Seed,
    Gap,
    Quiet,
    OneRow,
    Sparse,
    Dense,
}

fn is_composite_series(descriptor: &Descriptor, instance: &Instance) -> bool {
    descriptor.columns.len() > 1
        || descriptor.key.contains("<< 32")
        || instance.params.iter().any(|(_, v)| matches!(v, "mix" | "parts" | "classes" | "types" | "branches"))
}

fn series_parts(descriptor: &Descriptor) -> u32 {
    u32::try_from(descriptor.columns.len()).unwrap_or(1).clamp(2, 4)
}

fn build_countries_state(cfg: &FixtureConfig, hour: i32) -> State {
    let cols: Vec<Column> = dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect();
    if in_gap(cfg, hour) {
        return State::with_missing(Table::new(cols), Arc::from(GAP_REASON));
    }
    let mut table = Table::new(cols);
    for slot in 0..cfg.countries {
        let holder_slot = match cfg.reused_slot {
            Some((s, at)) if slot == s && hour >= at => s + 1,
            _ => slot,
        };
        let tag = tag_for(holder_slot);
        let name = label_for(holder_slot, cfg.long_labels);
        let key = RowKey::new(format!("{tag}#{slot}"));
        let cells = vec![
            Cell::Text(known_text(&name)),
            Cell::Paint(Paint::Series((slot % 20) as u8)),
            Cell::Empty,
            Cell::Text(known_text(&tag)),
        ];
        let _ = table.push(key, cells);
    }
    State::new(table)
}

fn build_holders_state(cfg: &FixtureConfig, hour: i32) -> State {
    let cols: Vec<Column> = dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect();
    let mut table = Table::new(cols);
    for slot in 0..cfg.countries {
        let tag = tag_for(slot);
        let name = label_for(slot, cfg.long_labels);
        if let Some((reused, at)) = cfg.reused_slot
            && slot == reused
        {
            let first_last = if hour >= at { known_val(i64::from(at - 1), 0) } else { Cell::Empty };
            let _ = table.push(
                RowKey::new(format!("{tag}#{slot}@0")),
                vec![
                    Cell::Text(known_text(&name)),
                    Cell::Paint(Paint::Series((slot % 20) as u8)),
                    Cell::Empty,
                    Cell::Text(known_text(&tag)),
                    known_val(i64::from(slot), 0),
                    known_val(0, 0),
                    first_last,
                ],
            );
            if hour >= at {
                let next_tag = tag_for(slot + 1);
                let next_name = label_for(slot + 1, cfg.long_labels);
                let _ = table.push(
                    RowKey::new(format!("{next_tag}#{slot}@{at}")),
                    vec![
                        Cell::Text(known_text(&next_name)),
                        Cell::Paint(Paint::Series(((slot + 1) % 20) as u8)),
                        Cell::Empty,
                        Cell::Text(known_text(&next_tag)),
                        known_val(i64::from(slot), 0),
                        known_val(i64::from(at), 0),
                        Cell::Empty,
                    ],
                );
            }
            continue;
        }
        let _ = table.push(
            RowKey::new(format!("{tag}#{slot}@0")),
            vec![
                Cell::Text(known_text(&name)),
                Cell::Paint(Paint::Series((slot % 20) as u8)),
                Cell::Empty,
                Cell::Text(known_text(&tag)),
                known_val(i64::from(slot), 0),
                known_val(0, 0),
                Cell::Empty,
            ],
        );
    }
    State::new(table)
}

fn slot_column(key: &str) -> bool {
    matches!(
        key,
        "slot"
            | "from"
            | "to"
            | "subject.slot"
            | "overlord.slot"
            | "country"
            | "owner"
            | "holder"
            | "sender"
            | "host"
            | "buyer"
            | "seller"
            | "target"
            | "attacker"
            | "defender"
            | "country.slot"
            | "owner.slot"
            | "target.slot"
    )
}

fn cell_for_column(spec: &ColumnSpec, row_idx: u32, hour: i32, cfg: &FixtureConfig, scale_base: i64) -> Cell {
    let countries = cfg.countries.max(1);
    let slot = row_idx % countries;
    let other_slot = (row_idx + 1) % countries;
    match (spec.key, spec.kind) {
        ("name", _) => Cell::Text(known_text(&label_for(slot, cfg.long_labels))),
        ("paint", _) => Cell::Paint(Paint::Series((slot % 20) as u8)),
        ("art" | "last-hour", _) => Cell::Empty,
        ("tag", _) => Cell::Text(known_text(&tag_for(slot))),
        ("parent", CellKind::Text) => Cell::Empty,
        ("faction", CellKind::Text) => Cell::Text(known_text(&format!("faction#{}", slot % 4))),
        ("faction-name", CellKind::Text) => Cell::Text(known_text(&format!("Coalition {}", slot % 4))),
        ("owner" | "country", CellKind::Text) => Cell::Text(known_text(&format!("{}#{slot}", tag_for(slot)))),
        ("to" | "target" | "target.slot" | "host" | "defender" | "overlord.slot" | "buyer", CellKind::Value) => known_val(i64::from(other_slot), spec.decimals),
        (k, CellKind::Value) if slot_column(k) => known_val(i64::from(slot), spec.decimals),
        ("progress" | "percent" | "share" | "efficiency" | "decryption", CellKind::Value) => {
            let pct = ((i64::from(row_idx) * 7 + i64::from(hour) / 24) % 100) * 10i64.pow(u32::from(spec.decimals));
            known_val(pct, spec.decimals)
        }
        ("lower", CellKind::Value) => known_val(0, spec.decimals),
        ("upper", CellKind::Value) => known_val(1_000 * 10i64.pow(u32::from(spec.decimals)), spec.decimals),
        ("score", CellKind::Value) => known_val(((i64::from(row_idx) * 37 + i64::from(hour) / 24) % 950 + 10) * 10i64.pow(u32::from(spec.decimals)), spec.decimals),
        ("condition", CellKind::Value) => known_val(i64::from((row_idx + (hour as u32) / 24) % 7), spec.decimals),
        (_, CellKind::Text) => Cell::Text(known_text(&format!("Item {row_idx:03}"))),
        (_, CellKind::Paint) => Cell::Paint(Paint::Series((row_idx % 20) as u8)),
        (_, CellKind::Art) => Cell::Empty,
        (_, CellKind::Value) => {
            let raw = (scale_base + i64::from(row_idx) * 17 + i64::from(hour.div_euclid(24)) * 3) * 10i64.pow(u32::from(spec.decimals));
            known_val(raw.max(1), spec.decimals)
        }
    }
}

fn is_parts_table(descriptor: &Descriptor) -> bool {
    descriptor.columns.iter().any(|c| c.key == dataset::parts::OWNER.key)
        && descriptor.columns.iter().any(|c| c.key == dataset::parts::PART.key)
        && descriptor.columns.iter().any(|c| c.key == dataset::parts::PARENT.key)
        && descriptor.columns.iter().any(|c| c.key == dataset::parts::VALUE)
}

fn parts_table_state(descriptor: &Descriptor, cfg: &FixtureConfig, hour: i32) -> State {
    let cols: Vec<Column> = descriptor.columns.iter().map(|c| Column::new(c.key, if c.label.is_empty() { c.key } else { c.label })).collect();
    if in_gap(cfg, hour) {
        return State::with_missing(Table::new(cols), Arc::from(GAP_REASON));
    }
    let mut table = Table::new(cols);
    let count = cfg.table_rows.min(40);
    let decimals = descriptor.columns.iter().find(|c| c.key == dataset::parts::VALUE).map_or(0, |c| c.decimals);
    let unit = 10i64.pow(u32::from(decimals));
    for i in 0..count {
        let slot = i % cfg.countries.max(1);
        let owner = format!("{}#{slot}", tag_for(slot));
        let row_hour = match hour_mode(cfg, hour, 0) {
            ChangeKind::OneRow if i != 0 => 0,
            ChangeKind::Sparse if i >= 8 => 0,
            _ => hour,
        };
        let step = i64::from(row_hour.div_euclid(24));
        let p0 = (200 + i64::from(i) * 5 + step * 3) * unit;
        let p1 = (120 + i64::from(i) * 3 + step * 2) * unit;
        let entries: [(String, Option<&str>, i64, &str, u8); 3] = [
            (owner.clone(), None, p0 + p1, "Total", (slot % 20) as u8),
            (format!("{owner}/part0"), Some("part0"), p0, "Branch A", 0),
            (format!("{owner}/part1"), Some("part1"), p1, "Branch B", 1),
        ];
        for (row_key, part, val, name, swatch) in entries {
            let cells: Vec<Cell> = descriptor
                .columns
                .iter()
                .map(|spec| match spec.key {
                    k if k == dataset::parts::OWNER.key => Cell::Text(known_text(&owner)),
                    k if k == dataset::parts::PART.key => part.map_or(Cell::Empty, |p| Cell::Text(known_text(p))),
                    k if k == dataset::parts::PARENT.key => Cell::Empty,
                    k if k == dataset::parts::NAME.key => Cell::Text(known_text(name)),
                    k if k == dataset::parts::PAINT.key => Cell::Paint(Paint::Series(swatch)),
                    k if k == dataset::parts::ART.key => Cell::Empty,
                    k if k == dataset::parts::VALUE => known_val(val, decimals),
                    k if k == dataset::COMPOSITION.key => Cell::Empty,
                    _ => cell_for_column(spec, i, row_hour, cfg, 100),
                })
                .collect();
            let _ = table.push(RowKey::new(row_key), cells);
        }
    }
    State::new(table)
}

fn faction_pools_state(descriptor: &Descriptor, cfg: &FixtureConfig, hour: i32) -> State {
    let cols: Vec<Column> = descriptor.columns.iter().map(|c| Column::new(c.key, if c.label.is_empty() { c.key } else { c.label })).collect();
    if in_gap(cfg, hour) {
        return State::with_missing(Table::new(cols), Arc::from(GAP_REASON));
    }
    let mut table = Table::new(cols);
    let step = i64::from(hour.div_euclid(24));
    let amount_decimals = descriptor.columns.iter().find(|c| c.key == "amount").map_or(5, |c| c.decimals);
    let amount_unit = 10i64.pow(u32::from(amount_decimals));
    let make_row = |faction: &str, pool: &str, name: &str, swatch: u8, tag: Option<&str>, manpower: Option<i64>, amount: Option<i64>| -> Vec<Cell> {
        descriptor
            .columns
            .iter()
            .map(|spec| match spec.key {
                "faction" => Cell::Text(known_text(faction)),
                "pool" => Cell::Text(known_text(pool)),
                "name" => Cell::Text(known_text(name)),
                "paint" => Cell::Paint(Paint::Series(swatch)),
                "art" => Cell::Empty,
                "tag" => tag.map_or(Cell::Empty, |t| Cell::Text(known_text(t))),
                "manpower" => manpower.map_or(Cell::Empty, |v| known_val(v, spec.decimals)),
                "amount" => amount.map_or(Cell::Empty, |v| known_val(v, spec.decimals)),
                _ => Cell::Empty,
            })
            .collect()
    };
    for f in 0..4u32 {
        let faction = format!("faction#{f}");
        let m0 = 5_000 + i64::from(f) * 400 + step * 25;
        let m1 = 3_000 + i64::from(f) * 200 + step * 15;
        let _ = table.push(RowKey::new(format!("{faction}/manpower")), make_row(&faction, "manpower", "Manpower pool", (f % 20) as u8, None, Some(m0 + m1), None));
        let _ = table.push(RowKey::new(format!("{faction}/manpower#0")), make_row(&faction, "manpower", &label_for(f, cfg.long_labels), (f % 20) as u8, Some(&tag_for(f)), Some(m0), None));
        let _ = table.push(RowKey::new(format!("{faction}/manpower#1")), make_row(&faction, "manpower", &label_for(f + 4, cfg.long_labels), ((f + 4) % 20) as u8, Some(&tag_for(f + 4)), Some(m1), None));
        let _ = table.push(RowKey::new(format!("{faction}/resource#0")), make_row(&faction, "resources", "Steel", 0, None, None, Some((120 + step * 2) * amount_unit)));
        let _ = table.push(RowKey::new(format!("{faction}/resource#1")), make_row(&faction, "resources", "Fuel", 1, None, None, Some((80 + step) * amount_unit)));
        let _ = table.push(RowKey::new(format!("{faction}/research")), make_row(&faction, "research", "Scientist base", 2, None, None, Some((15 + step) * amount_unit)));
        let _ = table.push(RowKey::new(format!("{faction}/research#0")), make_row(&faction, "research", &label_for(f, cfg.long_labels), (f % 20) as u8, Some(&tag_for(f)), None, None));
        let _ = table.push(RowKey::new(format!("{faction}/doctrine#0")), make_row(&faction, "doctrine", "Shared Doctrine Alpha", 3, None, None, None));
    }
    State::new(table)
}

fn generic_table_state(descriptor: &Descriptor, cfg: &FixtureConfig, hour: i32, delta_seed: i64) -> State {
    if descriptor.name == "wars.faction-pools" {
        return faction_pools_state(descriptor, cfg, hour);
    }
    if is_parts_table(descriptor) {
        return parts_table_state(descriptor, cfg, hour);
    }
    let cols: Vec<Column> = descriptor.columns.iter().map(|c| Column::new(c.key, if c.label.is_empty() { c.key } else { c.label })).collect();
    if in_gap(cfg, hour) {
        return State::with_missing(Table::new(cols), Arc::from(GAP_REASON));
    }
    let mut table = Table::new(cols);
    let has_from_to = descriptor.columns.iter().any(|c| c.key == "from") && descriptor.columns.iter().any(|c| c.key == "to");
    let has_subject_overlord = descriptor.columns.iter().any(|c| c.key == "subject.slot") && descriptor.columns.iter().any(|c| c.key == "overlord.slot");
    let row_count = if has_from_to || has_subject_overlord { cfg.table_rows.min(64) } else { cfg.table_rows };
    let countries = cfg.countries.max(1);
    for i in 0..row_count {
        let slot = i % countries;
        let other = (i + 1) % countries;
        let commander = descriptor.name == "land.leader-choices" || descriptor.name == "land.leader-career";
        let division = descriptor.name == "land.division-choices";
        let key = if commander {
            RowKey::new((1_000 + u64::from(i)).to_string())
        } else if division {
            RowKey::new(u64::from(i).to_string())
        } else if descriptor.name == "land.army" || descriptor.name == "world.factories" || descriptor.name == "wars.factions" {
            RowKey::new(format!("{}#{slot}", tag_for(slot)))
        } else if has_from_to || has_subject_overlord {
            RowKey::new(format!("{slot}>{other}"))
        } else if descriptor.key.starts_with('#') || descriptor.name == "world.weather" {
            RowKey::new(format!("#{i}"))
        } else {
            RowKey::new(format!("{}#{slot}", tag_for(slot)))
        };
        let row_hour = match hour_mode(cfg, hour, 0) {
            ChangeKind::OneRow if i != 0 => 0,
            ChangeKind::Sparse if i >= 8 => 0,
            _ => hour,
        };
        let cells: Vec<Cell> = descriptor
            .columns
            .iter()
            .map(|spec| match spec.key {
                "kind" if commander => known_val(1, spec.decimals),
                "serving" if commander || division => known_val(1, spec.decimals),
                _ => cell_for_column(spec, i, row_hour, cfg, 100 + delta_seed),
            })
            .collect();
        let _ = table.push(key, cells);
    }
    if descriptor.name == "wars.casualty-pairs" {
        for slot in 0..countries.min(64) {
            let cells: Vec<Cell> = descriptor
                .columns
                .iter()
                .map(|spec| match spec.key {
                    "to" => Cell::Empty,
                    "dealt" => Cell::Value(Value::NotApplicable(dataset::rows::reason(ABSENT))),
                    _ => cell_for_column(spec, slot, hour, cfg, 100 + delta_seed),
                })
                .collect();
            let _ = table.push(RowKey::new(format!("{}#{slot}", tag_for(slot))), cells);
        }
    }
    State::new(table)
}

fn write_chain_unit(cache: &Cache, recording: &Recording, instance: &Instance, chunk: Span, cfg: &FixtureConfig) {
    let key = dataset::cache_key(recording, instance, chunk);
    let descriptor = instance.descriptor;
    let state_at = |hour: i32| -> State {
        match descriptor.name {
            "world.countries" => build_countries_state(cfg, hour),
            "world.holders" => build_holders_state(cfg, hour),
            _ => generic_table_state(descriptor, cfg, hour, 0),
        }
    };
    let initial = Arc::new(state_at(chunk.first()));
    let mut writer = cache.writer(&key, chunk, || StateCodec::of(descriptor), || Arc::clone(&initial)).expect("open chain writer");
    let mut current = initial;
    for hour in (chunk.first() + 1)..=chunk.last() {
        let changed = match descriptor.name {
            "world.countries" | "world.holders" => {
                cfg.reused_slot.is_some_and(|(_, at)| hour == at)
                    || cfg.gap.is_some_and(|(a, z)| hour == a || hour == z + 1)
            }
            _ => !matches!(hour_mode(cfg, hour, chunk.first()), ChangeKind::Quiet),
        };
        if changed {
            current = Arc::new(state_at(hour));
        }
        let day = chunk.day_of(hour);
        if chunk.day_end(day) == hour && writer.next_day() == Some(day) {
            writer.append_day(day, Some(&current)).expect("append chain day");
        }
        if changed {
            writer.append_hour(hour, Some(&current)).expect("append chain hour");
        } else {
            writer.append_hour(hour, None).expect("append quiet chain hour");
        }
    }
    writer.close().expect("close chain writer");
}

fn write_series_unit(cache: &Cache, recording: &Recording, instance: &Instance, chunk: Span, cfg: &FixtureConfig) {
    let descriptor = instance.descriptor;
    let composite = is_composite_series(descriptor, instance);
    let parts = if composite { series_parts(descriptor) } else { 1 };
    let count = if composite { cfg.countries.min(250) } else { cfg.countries };
    let mut out = SeriesOut::new(ABSENT);
    let mut hours: Vec<(i32, Vec<u8>)> = Vec::with_capacity(usize::try_from(dataset::hours(chunk)).unwrap_or(0));
    let mut builder = LevelBuilder::new(chunk);
    for hour in chunk.first()..=chunk.last() {
        out.begin(hour);
        let mode = hour_mode(cfg, hour, chunk.first());
        if mode == ChangeKind::Gap {
            out.dark(Dark::Gap(Arc::from(GAP_REASON)));
        } else {
            let relit = out.lit();
            let update_range = match mode {
                ChangeKind::Seed | ChangeKind::Dense => 0..count,
                ChangeKind::OneRow => 0..1.min(count),
                ChangeKind::Sparse => 0..8.min(count),
                ChangeKind::Quiet if relit => 0..count,
                ChangeKind::Quiet | ChangeKind::Gap => 0..0,
            };
            let step = i64::from(hour.div_euclid(24));
            for slot in update_range {
                for part in 0..parts {
                    let key = if composite { views::series::part_key(u64::from(slot), part) } else { u64::from(slot) };
                    let val = 1_000 + i64::from(slot) * 13 + i64::from(part) * 7 + step * 5;
                    out.set(key, Reading::Value(val));
                }
            }
        }
        let mut bytes = Vec::new();
        if hour == chunk.first() {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        builder.hour(hour, &bytes).expect("series level builder");
        hours.push((hour, bytes));
    }
    let hour_key = dataset::stream_key(recording, instance, chunk, Level::Hour);
    let mut hw = cache.stream_writer(&hour_key, chunk, &hours[0].1).expect("open series hour stream");
    for (hour, bytes) in hours.iter().skip(1) {
        hw.append_hour(*hour, bytes).expect("append series hour");
    }
    hw.close().expect("close series hour stream");
    for (level, &shift) in LEVELS.iter().enumerate() {
        let entries = builder.ready(level, chunk.last());
        let span = level_span(chunk, shift);
        let lkey = dataset::stream_key(recording, instance, chunk, Level::Shift(shift));
        let mut lw = cache.stream_writer(&lkey, span, &entries[0].1).expect("open series level stream");
        for (bucket, bytes) in entries.iter().skip(1) {
            lw.append_hour(*bucket, bytes).expect("append series level");
        }
        lw.close().expect("close series level stream");
    }
}

fn write_history_unit(cache: &Cache, recording: &Recording, instance: &Instance, chunk: Span, cfg: &FixtureConfig) {
    let lanes = cfg.countries.min(64).max(2);
    let mut out = HistoryOut::new();
    let mut hours: Vec<(i32, Vec<u8>)> = Vec::with_capacity(usize::try_from(dataset::hours(chunk)).unwrap_or(0));
    let mut builder = LevelBuilder::new(chunk);
    for hour in chunk.first()..=chunk.last() {
        out.begin(hour);
        let mode = hour_mode(cfg, hour, chunk.first());
        if mode == ChangeKind::Gap {
            out.dark(Dark::Gap(Arc::from(GAP_REASON)));
        } else {
            let relit = out.lit();
            if hour == chunk.first() || relit {
                for lane in 0..lanes {
                    let key = (u64::from(lane) << 32) | 1;
                    out.present(key, u64::from(lane), 1, hour == chunk.first());
                }
            } else if cfg.one_change_hours.contains(&hour) {
                let run_id = i64::from(hour) + 10;
                out.absent(1);
                out.present(1, 0, run_id, true);
            } else if mode == ChangeKind::Sparse {
                let lane = u64::from((hour.div_euclid(24) as u32) % lanes);
                let key = (lane << 32) | 1;
                out.absent(key);
                out.present(key, lane, i64::from(hour) + 100, true);
            }
        }
        let mut bytes = Vec::new();
        if hour == chunk.first() {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        builder.hour(hour, &bytes).expect("history level builder");
        hours.push((hour, bytes));
    }
    let hour_key = dataset::stream_key(recording, instance, chunk, Level::Hour);
    let mut hw = cache.stream_writer(&hour_key, chunk, &hours[0].1).expect("open history hour stream");
    for (hour, bytes) in hours.iter().skip(1) {
        hw.append_hour(*hour, bytes).expect("append history hour");
    }
    hw.close().expect("close history hour stream");
    for (level, &shift) in LEVELS.iter().enumerate() {
        let entries = builder.ready(level, chunk.last());
        let span = level_span(chunk, shift);
        let lkey = dataset::stream_key(recording, instance, chunk, Level::Shift(shift));
        let mut lw = cache.stream_writer(&lkey, span, &entries[0].1).expect("open history level stream");
        for (bucket, bytes) in entries.iter().skip(1) {
            lw.append_hour(*bucket, bytes).expect("append history level");
        }
        lw.close().expect("close history level stream");
    }
}

fn write_log_unit(cache: &Cache, recording: &Recording, instance: &Instance, chunk: Span, cfg: &FixtureConfig) {
    let descriptor = instance.descriptor;
    let indexed: Vec<u8> = descriptor.columns.iter().enumerate().filter(|(_, c)| c.indexed).filter_map(|(i, _)| u8::try_from(i).ok()).collect();
    let mut out = LogOut::new(descriptor);
    let mut hours: Vec<(i32, Vec<u8>)> = Vec::with_capacity(usize::try_from(dataset::hours(chunk)).unwrap_or(0));
    let mut builder = IndexBuilder::new(chunk);
    let mut next_id = 1u64;
    for hour in chunk.first()..=chunk.last() {
        out.begin(hour);
        let mode = hour_mode(cfg, hour, chunk.first());
        if mode == ChangeKind::Gap {
            out.dark(Dark::Gap(Arc::from(GAP_REASON)));
        } else {
            out.lit();
            let births = match mode {
                ChangeKind::Seed => 4,
                ChangeKind::OneRow => 1,
                ChangeKind::Sparse => 1,
                ChangeKind::Dense => 2,
                ChangeKind::Quiet | ChangeKind::Gap => 0,
            };
            for k in 0..births {
                let row_idx = ((hour as u32) + k) % cfg.countries.max(1);
                let cells: Vec<Cell> = descriptor.columns.iter().map(|spec| cell_for_column(spec, row_idx, hour, cfg, 50)).collect();
                let index: Vec<(u8, u64)> = indexed.iter().map(|&col| (col, u64::from(row_idx))).collect();
                out.born(Birth { id: next_id, index, cells, children: Vec::new() });
                next_id += 1;
            }
        }
        let mut bytes = Vec::new();
        if hour == chunk.first() {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        builder.hour(hour, &bytes).expect("log index builder");
        hours.push((hour, bytes));
    }
    let hour_key = dataset::stream_key(recording, instance, chunk, Level::Hour);
    let mut hw = cache.stream_writer(&hour_key, chunk, &hours[0].1).expect("open log hour stream");
    for (hour, bytes) in hours.iter().skip(1) {
        hw.append_hour(*hour, bytes).expect("append log hour");
    }
    hw.close().expect("close log hour stream");
    for (level, &shift) in LEVELS.iter().enumerate() {
        let entries = builder.ready(level, chunk.last());
        let span = level_span(chunk, shift);
        let lkey = dataset::stream_key(recording, instance, chunk, Level::Shift(shift));
        let mut lw = cache.stream_writer(&lkey, span, &entries[0].1).expect("open log level stream");
        for (bucket, bytes) in entries.iter().skip(1) {
            lw.append_hour(*bucket, bytes).expect("append log level");
        }
        lw.close().expect("close log level stream");
    }
}

pub fn build_fixture(tag: &str, cfg: &FixtureConfig, units: &[(Registration, Instance)]) -> BuiltFixture {
    let dir = scratch_dir(tag);
    let cache = Cache::new(&dir, u64::MAX).expect("create cache");
    let last = i32::try_from(cfg.hours).expect("positive hours") - 1;
    let span = Span::new(0, last).expect("valid span");
    let recording = Recording { identity: format!("perf-{tag}").into_bytes(), branch: 1, segments: vec![(0, 0, last)], content: None };
    let chunks = dataset::chunks(span);
    for (registration, instance) in units {
        for &chunk in &chunks {
            if registration.chain() {
                write_chain_unit(&cache, &recording, instance, chunk, cfg);
            }
            match registration.streams() {
                Some(Kind::Series) => write_series_unit(&cache, &recording, instance, chunk, cfg),
                Some(Kind::History) => write_history_unit(&cache, &recording, instance, chunk, cfg),
                Some(Kind::Log) => write_log_unit(&cache, &recording, instance, chunk, cfg),
                None => {}
            }
        }
    }
    if !cfg.withheld.is_empty() {
        let manifest = Manifest { recording: recording.clone(), span };
        let lines: Vec<(String, u32, Reported)> = units
            .iter()
            .map(|(_, inst)| {
                let status = if cfg.withheld.iter().any(|w| w == inst.name() || w == &inst.to_string()) {
                    Reported::Withheld(WITHHELD_REASON.to_owned())
                } else {
                    Reported::Whole
                };
                (inst.to_string(), inst.descriptor.version, status)
            })
            .collect();
        dataset::write_report(&cache, &manifest, &lines).expect("write withheld report");
    }
    BuiltFixture { dir, cache, recording, span }
}

pub fn default_options(view: &'static View, country: &str) -> Options {
    let mut given: Vec<(String, OptionValue)> = Vec::new();
    if let Some(choose) = view.choose {
        if let Some(spec) = view.options.iter().find(|spec| spec.name == choose.option) {
            match spec.kind.plain() {
                OptionKind::Country => given.push((spec.name.to_owned(), OptionValue::Country(Some(Arc::from(country))))),
                OptionKind::Countries => given.push((spec.name.to_owned(), OptionValue::Countries(vec![Arc::from(country)]))),
                OptionKind::Row(choices) => {
                    let key = if choices.dataset.name == "land.division-choices" { "0" } else { "faction#0" };
                    given.push((spec.name.to_owned(), OptionValue::Row(Some(Arc::from(key)))));
                }
                OptionKind::Rows(_) => given.push((spec.name.to_owned(), OptionValue::Rows(vec![Arc::from("faction#0")]))),
                _ => {}
            }
        } else {
            given.push((choose.option.to_owned(), OptionValue::Country(Some(Arc::from(country)))));
        }
    }
    view.options(given).unwrap_or_else(|e| panic!("default options for {} refused: {e}", view.id()))
}

pub fn all_default_page_views() -> Vec<&'static View> {
    catalogue::views().collect()
}

pub fn family_name(family: Family) -> &'static str {
    match family {
        Family::Bars => "bars",
        Family::Table => "table",
        Family::Meter => "meter",
        Family::Breakdown => "breakdown",
        Family::Card => "card",
        Family::Flow => "flow",
        Family::HeatMatrix => "heat_matrix",
        Family::TimeChart => "time_chart",
        Family::Timeline => "timeline",
        Family::HeatLanes => "heat_lanes",
    }
}

pub fn generated_60_views(target_count: usize) -> Vec<&'static View> {
    let families = [
        Family::Bars,
        Family::Table,
        Family::Meter,
        Family::Breakdown,
        Family::Card,
        Family::Flow,
        Family::HeatMatrix,
        Family::HeatLanes,
        Family::TimeChart,
        Family::Timeline,
    ];
    let mut by_family: BTreeMap<usize, Vec<&'static View>> = BTreeMap::new();
    for view in catalogue::views() {
        if let Some(pos) = families.iter().position(|f| *f == view.family) {
            by_family.entry(pos).or_default().push(view);
        }
    }
    let mut out = Vec::with_capacity(target_count.max(60));
    let mut round = 0usize;
    while out.len() < target_count.max(60) {
        let mut added = false;
        for pos in 0..families.len() {
            if out.len() >= target_count.max(60) {
                break;
            }
            if let Some(list) = by_family.get(&pos)
                && !list.is_empty()
            {
                out.push(list[round % list.len()]);
                added = true;
            }
        }
        if !added {
            break;
        }
        round += 1;
    }
    out
}

pub fn collect_units(page: &dashboard_engine::Page) -> Vec<(Registration, Instance)> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut units = Vec::new();
    for (_, instance) in page.sources() {
        let key = instance.to_string();
        if seen.insert(key) {
            let registration = catalogue::dataset(instance.name()).unwrap_or_else(|| panic!("{instance} has no production registration"));
            units.push((registration, instance.clone()));
        }
    }
    units
}
