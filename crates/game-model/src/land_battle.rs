use std::collections::BTreeMap;

use crate::battle_link::{HourSpan, LandBattleKey, merge_spans};

pub const LOSSES_SO_FAR: &str = "Losses counted so far; actual losses may be higher. The game counts a side's losses only as its divisions leave the battle.";
pub const IC_UNRECORDED: &str = "IC lost not recorded: a lost design has no recorded build cost, or the equipment lost was not read";
pub const MEN_UNREAD: &str = "Men not recorded";
pub const MEN_PARTIAL_REASON: &str = "Men not recorded: a division’s manpower was not read";
pub const RESULT_ONLY_MEN: &str = "This result could not be matched to a recorded live battle, so its men in battle are not known";
pub const NOT_AT_THIS_HOUR: &str = "Not recorded at this hour";
pub const DIVISIONS_NOT_RECORDED: &str = "Divisions not recorded";
pub const CASUALTIES_NOT_RECORDED: &str = "Casualties not recorded";
pub const PROGRESS_NOT_RECORDED: &str = "Progress not recorded";
pub const RESULT_NOT_RECORDED: &str = "Battle result not recorded";
pub const TERRAIN_PROVINCE_MISSING: &str = "Province not recorded";
pub const NO_EQUIPMENT_READ: &str = "No equipment read reached this hour.";
pub const COUNTRIES_GAP: &str = "The battle’s countries are not recorded at this hour.";
pub const COUNTRIES_INCOMPLETE: &str = "The recording does not list every country on this side.";
pub const END_HOUR_MISSING: &str = "The recording does not give an ending hour.";
pub const DESIGN_NAME_MISSING: &str = "Name not recorded";
pub const GAP_RESULT_REASON: &str = "The recording does not cover this hour of the battle.";

pub const FIXED5_DECIMALS: u8 = 5;
pub const FIXED5_SCALE: i128 = 100_000;

pub fn nice_ceiling(max: i64) -> i64 {
    let target = max.max(1);
    let mut base = 1_i64;
    while let Some(next) = base.checked_mul(10) {
        if next > target {
            break;
        }
        base = next;
    }
    for step in [1_i64, 2, 5, 10] {
        if let Some(cand) = base.checked_mul(step)
            && cand >= target
        {
            return cand;
        }
    }
    target
}

pub fn design_ic_fixed5(amount_raw: i64, build_cost_fixed5: i64) -> Option<i64> {
    if amount_raw == 0 {
        return Some(0);
    }
    let product = i128::from(build_cost_fixed5).checked_mul(i128::from(amount_raw))? / FIXED5_SCALE;
    i64::try_from(product).ok()
}

pub fn total_ic_fixed5(items: &[(i64, Option<i64>)]) -> Option<i64> {
    let mut total = 0_i128;
    for &(amount_raw, build_cost) in items {
        if amount_raw == 0 {
            continue;
        }
        let cost = build_cost?;
        let part = i128::from(cost).checked_mul(i128::from(amount_raw))? / FIXED5_SCALE;
        total = total.checked_add(part)?;
    }
    i64::try_from(total).ok()
}

pub fn format_whole_fixed5(raw: i64) -> String {
    let neg = raw < 0;
    let abs = i128::from(raw).abs();
    let rounded = (abs + FIXED5_SCALE / 2) / FIXED5_SCALE;
    if neg && rounded != 0 {
        format!("-{rounded}")
    } else {
        rounded.to_string()
    }
}

pub fn format_exact_fixed5(raw: i64) -> String {
    let neg = raw < 0;
    let abs = i128::from(raw).abs();
    let whole = abs / FIXED5_SCALE;
    let frac = abs % FIXED5_SCALE;
    let sign = if neg && abs != 0 { "-" } else { "" };
    if frac == 0 {
        return format!("{sign}{whole}");
    }
    let frac_str = format!("{frac:05}");
    let trimmed = frac_str.trim_end_matches('0');
    format!("{sign}{whole}.{trimmed}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BattleResult {
    Ongoing,
    AttackerWon,
    DefenderWon,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResultAt {
    Ongoing,
    UnderWay,
    AttackerWon,
    DefenderWon,
    Unknown { reason: String },
    Gap { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Figure<T> {
    Known { value: T, so_far: bool },
    Missing(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CourseRun {
    pub first_hour: i32,
    pub last_hour: i32,
    pub divisions: [Option<u32>; 2],
    pub men: [Result<i64, String>; 2],
    pub countries: [Vec<u32>; 2],
    pub countries_unknown: [bool; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipmentEntry {
    pub variant: u64,
    pub name: Option<String>,
    pub name_missing: Option<String>,
    pub amount_raw: i64,
    pub ic_fixed5: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LossRead {
    pub hour: i32,
    pub terminal: bool,
    pub manpower: [Result<i64, String>; 2],
    pub ic_fixed5: [Result<i64, String>; 2],
    pub equipment: [Result<Vec<EquipmentEntry>, String>; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressRead {
    pub hour: i32,
    pub attacker: Result<i64, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedDesignLoss {
    pub name: String,
    pub name_missing: Option<String>,
    pub amount_raw: i64,
    pub ic_fixed5: Option<i64>,
    pub designs: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipmentAt {
    pub hour: i32,
    pub terminal: bool,
    pub sides: [Result<Vec<MergedDesignLoss>, String>; 2],
    pub zero_counts: [usize; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideFigures {
    pub divisions: Figure<u32>,
    pub men: Figure<i64>,
    pub casualties: Figure<i64>,
    pub ic_fixed5: Figure<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideCountries {
    pub slots: Vec<u32>,
    pub missing_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChartRun {
    pub first_hour: i32,
    pub last_hour: i32,
    pub value: i64,
    pub break_before: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandBattleCourse {
    pub key: LandBattleKey,
    pub start_hour: i32,
    pub start_exact: bool,
    pub end_hour: Option<i32>,
    pub end_seen: bool,
    pub end_missing: Option<String>,
    pub province: Option<u32>,
    pub place: Option<String>,
    pub place_missing: Option<String>,
    pub terrain: Option<String>,
    pub terrain_missing: Option<String>,
    pub result: BattleResult,
    pub result_missing: Option<String>,
    pub final_countries: [Vec<u32>; 2],
    pub final_countries_unknown: [bool; 2],
    pub peak_divisions: [Option<u32>; 2],
    pub men_missing: Option<String>,
    pub ic_missing: Option<String>,
    pub runs: Vec<CourseRun>,
    pub reads: Vec<LossRead>,
    pub progress: Vec<ProgressRead>,
    pub gaps: Vec<HourSpan>,
}

fn latest_read(reads: &[LossRead], reach: i32) -> Option<&LossRead> {
    let mut found = None;
    for read in reads {
        if read.hour > reach {
            break;
        }
        found = Some(read);
    }
    found
}

fn merge_side_equipment(entries: &[EquipmentEntry], named: &dyn Fn(u64) -> Option<String>) -> (Vec<MergedDesignLoss>, usize) {
    let mut by_name: BTreeMap<String, MergedDesignLoss> = BTreeMap::new();
    for item in entries {
        let label = named(item.variant).or_else(|| item.name.clone()).unwrap_or_else(|| DESIGN_NAME_MISSING.to_owned());
        by_name
            .entry(label.clone())
            .and_modify(|held| {
                held.amount_raw = held.amount_raw.saturating_add(item.amount_raw);
                held.ic_fixed5 = match (held.ic_fixed5, item.ic_fixed5) {
                    (Some(a), Some(b)) => a.checked_add(b),
                    _ => None,
                };
                held.designs += 1;
                if held.name_missing.is_none() {
                    held.name_missing.clone_from(&item.name_missing);
                }
            })
            .or_insert_with(|| MergedDesignLoss {
                name: label,
                name_missing: item.name_missing.clone(),
                amount_raw: item.amount_raw,
                ic_fixed5: item.ic_fixed5,
                designs: 1,
            });
    }
    let mut zero = 0usize;
    let mut listed: Vec<MergedDesignLoss> = Vec::with_capacity(by_name.len());
    for entry in by_name.into_values() {
        if entry.amount_raw == 0 {
            zero += 1;
        } else {
            listed.push(entry);
        }
    }
    listed.sort_by(|a, b| b.amount_raw.cmp(&a.amount_raw).then_with(|| a.name.cmp(&b.name)));
    (listed, zero)
}

impl LandBattleCourse {
    pub fn has_terminal_by(&self, as_of: i32) -> bool {
        self.reads.iter().any(|read| read.terminal && read.hour <= as_of)
    }

    pub fn gated_end_hour(&self, as_of: i32) -> Option<i32> {
        self.end_hour.filter(|&hour| hour <= as_of)
    }

    pub fn settled(&self, local_hour: i32, span: Option<HourSpan>, as_of: i32) -> bool {
        if self.result == BattleResult::Ongoing {
            return false;
        }
        let Some(span) = span else {
            return false;
        };
        let decided = matches!(self.result, BattleResult::AttackerWon | BattleResult::DefenderWon);
        let ended = self.gated_end_hour(as_of).is_some() || decided || self.has_terminal_by(as_of) || self.end_seen;
        ended && local_hour >= span.last
    }

    pub fn run_covering(&self, hour: i32) -> Option<&CourseRun> {
        self.runs.iter().find(|run| run.first_hour <= hour && hour <= run.last_hour)
    }

    pub fn countries_at(&self, local_hour: i32, settled: bool) -> [SideCountries; 2] {
        if settled {
            return [0, 1].map(|side| {
                let slots = self.final_countries[side].clone();
                let missing = self.final_countries_unknown[side] || slots.is_empty();
                SideCountries {
                    slots,
                    missing_reason: missing.then(|| COUNTRIES_INCOMPLETE.to_owned()),
                }
            });
        }
        match self.run_covering(local_hour) {
            Some(run) => [0, 1].map(|side| {
                let slots = run.countries[side].clone();
                let missing = run.countries_unknown[side] || slots.is_empty();
                SideCountries {
                    slots,
                    missing_reason: missing.then(|| COUNTRIES_INCOMPLETE.to_owned()),
                }
            }),
            None => [0, 1].map(|_| SideCountries {
                slots: Vec::new(),
                missing_reason: Some(COUNTRIES_GAP.to_owned()),
            }),
        }
    }

    pub fn figures_at(
        &self,
        local_hour: i32,
        settled: bool,
        as_of: i32,
        format_hour: impl Fn(i32) -> String,
    ) -> [SideFigures; 2] {
        let run = if settled { self.runs.last() } else { self.run_covering(local_hour) };
        let reach = if settled { as_of } else { local_hour.min(as_of) };
        let read = latest_read(&self.reads, reach);
        [0, 1].map(|side| {
            let Some(run) = run else {
                if settled {
                    let divisions = match self.peak_divisions[side] {
                        Some(n) => Figure::Known { value: n, so_far: false },
                        None => Figure::Missing(DIVISIONS_NOT_RECORDED.to_owned()),
                    };
                    let men_reason = self.men_missing.clone().unwrap_or_else(|| {
                        if self.key.result_only_hour.is_some() {
                            RESULT_ONLY_MEN.to_owned()
                        } else {
                            MEN_UNREAD.to_owned()
                        }
                    });
                    let men = Figure::Missing(men_reason);
                    return self.figures_from_read(side, divisions, men, read, local_hour, &format_hour);
                }
                return SideFigures {
                    divisions: Figure::Missing(NOT_AT_THIS_HOUR.to_owned()),
                    men: Figure::Missing(NOT_AT_THIS_HOUR.to_owned()),
                    casualties: Figure::Missing(NOT_AT_THIS_HOUR.to_owned()),
                    ic_fixed5: Figure::Missing(NOT_AT_THIS_HOUR.to_owned()),
                };
            };
            let divisions = match run.divisions[side] {
                Some(n) => Figure::Known { value: n, so_far: false },
                None => Figure::Missing(DIVISIONS_NOT_RECORDED.to_owned()),
            };
            let men = match &run.men[side] {
                Ok(n) => Figure::Known { value: *n, so_far: false },
                Err(why) => Figure::Missing(why.clone()),
            };
            self.figures_from_read(side, divisions, men, read, local_hour, &format_hour)
        })
    }

    fn figures_from_read(
        &self,
        side: usize,
        divisions: Figure<u32>,
        men: Figure<i64>,
        read: Option<&LossRead>,
        local_hour: i32,
        format_hour: &impl Fn(i32) -> String,
    ) -> SideFigures {
        let Some(read) = read else {
            let lost_from = self.reads.iter().find(|r| r.manpower[side].is_ok()).map(|r| r.hour);
            let ic_from = self.reads.iter().find(|r| r.ic_fixed5[side].is_ok()).map(|r| r.hour);
            let until = |hour: Option<i32>| match hour {
                Some(h) if h > local_hour => format!(" until {}", format_hour(h)),
                _ => String::new(),
            };
            return SideFigures {
                divisions,
                men,
                casualties: Figure::Missing(format!("{CASUALTIES_NOT_RECORDED}{}", until(lost_from))),
                ic_fixed5: Figure::Missing(format!("IC lost not recorded{}", until(ic_from))),
            };
        };
        let so_far = !read.terminal;
        let casualties = match &read.manpower[side] {
            Ok(v) => Figure::Known { value: *v, so_far },
            Err(why) => Figure::Missing(why.clone()),
        };
        let ic_fixed5 = match &read.ic_fixed5[side] {
            Ok(v) => Figure::Known { value: *v, so_far },
            Err(why) => Figure::Missing(self.ic_missing.clone().unwrap_or_else(|| why.clone())),
        };
        SideFigures { divisions, men, casualties, ic_fixed5 }
    }

    pub fn result_at(&self, local_hour: i32, settled: bool) -> ResultAt {
        let gap = !settled && self.run_covering(local_hour).is_none();
        if gap {
            return ResultAt::Gap { reason: GAP_RESULT_REASON.to_owned() };
        }
        if self.result == BattleResult::Ongoing {
            return ResultAt::Ongoing;
        }
        if !settled {
            return ResultAt::UnderWay;
        }
        match self.result {
            BattleResult::Ongoing => ResultAt::Ongoing,
            BattleResult::AttackerWon => ResultAt::AttackerWon,
            BattleResult::DefenderWon => ResultAt::DefenderWon,
            BattleResult::Unknown => ResultAt::Unknown { reason: self.result_missing.clone().unwrap_or_else(|| RESULT_NOT_RECORDED.to_owned()) },
        }
    }

    pub fn covered_spans(&self) -> Vec<HourSpan> {
        let mut raw: Vec<HourSpan> = self
            .runs
            .iter()
            .filter_map(|run| HourSpan::new(run.first_hour, run.last_hour))
            .collect();
        for read in &self.reads {
            if read.terminal {
                raw.push(HourSpan { first: read.hour, last: read.hour });
            }
        }
        merge_spans(raw)
    }

    pub fn missing_spans(&self, from: i32, until: i32) -> Vec<HourSpan> {
        if from > until {
            return Vec::new();
        }
        let covered = merge_spans(
            self.runs
                .iter()
                .filter_map(|run| HourSpan::new(run.first_hour, run.last_hour)),
        );
        let mut missing = Vec::new();
        let mut next = from;
        for span in covered {
            if span.first > until {
                break;
            }
            if span.first > next
                && let Some(gap) = HourSpan::new(next, (span.first - 1).min(until))
            {
                missing.push(gap);
            }
            next = next.max(span.last.saturating_add(1));
        }
        if next <= until
            && let Some(gap) = HourSpan::new(next, until)
        {
            missing.push(gap);
        }
        missing
    }

    pub fn casualty_series(&self, at: i32) -> [Vec<ChartRun>; 2] {
        let covered = self.covered_spans();
        [0, 1].map(|side| step_series(self.reads.iter().map(|read| (read.hour, read.manpower[side].as_ref().ok().copied())), at, &covered))
    }

    pub fn progress_at(&self, local_hour: i32, as_of: i32) -> Figure<i64> {
        if self.run_covering(local_hour).is_none() {
            return Figure::Missing(NOT_AT_THIS_HOUR.to_owned());
        }
        let reach = local_hour.min(as_of);
        match self.progress.iter().take_while(|read| read.hour <= reach).last() {
            Some(ProgressRead { attacker: Ok(value), .. }) => Figure::Known { value: *value, so_far: false },
            Some(ProgressRead { attacker: Err(why), .. }) => Figure::Missing(why.clone()),
            None => Figure::Missing(PROGRESS_NOT_RECORDED.to_owned()),
        }
    }

    pub fn progress_series(&self, at: i32) -> Vec<ChartRun> {
        let live = merge_spans(self.runs.iter().filter_map(|run| HourSpan::new(run.first_hour, run.last_hour)));
        step_series(self.progress.iter().map(|read| (read.hour, read.attacker.as_ref().ok().copied())), at, &live)
    }

    pub fn division_series(&self, at: i32) -> [Vec<ChartRun>; 2] {
        [0, 1].map(|side| {
            let mut out: Vec<ChartRun> = Vec::new();
            let mut previous: Option<i32> = None;
            for run in &self.runs {
                if run.first_hour > at {
                    break;
                }
                let Some(count) = run.divisions[side] else {
                    previous = None;
                    continue;
                };
                let last = run.last_hour.min(at);
                let break_before = match previous {
                    None => !out.is_empty(),
                    Some(prev) => i64::from(run.first_hour) > i64::from(prev) + 1,
                };
                out.push(ChartRun {
                    first_hour: run.first_hour,
                    last_hour: last,
                    value: i64::from(count),
                    break_before,
                });
                previous = Some(last);
            }
            out
        })
    }

    pub fn equipment_at(&self, local_hour: i32, settled: bool, as_of: i32, named: &dyn Fn(u64) -> Option<String>) -> Option<EquipmentAt> {
        let reach = if settled { as_of } else { local_hour.min(as_of) };
        let read = latest_read(&self.reads, reach)?;
        let mut zero_counts = [0usize; 2];
        let mut sides: [Result<Vec<MergedDesignLoss>, String>; 2] = [Ok(Vec::new()), Ok(Vec::new())];
        for side in 0..2 {
            sides[side] = match &read.equipment[side] {
                Ok(entries) => {
                    let (merged, zeros) = merge_side_equipment(entries, named);
                    zero_counts[side] = zeros;
                    Ok(merged)
                }
                Err(why) => Err(why.clone()),
            };
        }
        Some(EquipmentAt {
            hour: read.hour,
            terminal: read.terminal,
            sides,
            zero_counts,
        })
    }
}

fn step_series(points: impl Iterator<Item = (i32, Option<i64>)>, at: i32, covered: &[HourSpan]) -> Vec<ChartRun> {
    let points: Vec<(i32, Option<i64>)> = points.filter(|&(hour, _)| hour <= at).collect();
    let mut raw = Vec::new();
    let mut broken = false;
    for (index, &(hour, value)) in points.iter().enumerate() {
        let Some(value) = value else {
            broken = true;
            continue;
        };
        let next_hour = points.get(index + 1).map_or(at.saturating_add(1), |&(next, _)| next);
        raw.push(ChartRun {
            first_hour: hour,
            last_hour: hour.max(next_hour.saturating_sub(1)).min(at),
            value,
            break_before: broken,
        });
        broken = false;
    }
    clip_to_covered(&raw, covered)
}

fn clip_to_covered(series: &[ChartRun], covered: &[HourSpan]) -> Vec<ChartRun> {
    let mut clipped: Vec<ChartRun> = Vec::new();
    for run in series {
        for span in covered {
            let first = run.first_hour.max(span.first);
            let last = run.last_hour.min(span.last);
            if first > last {
                continue;
            }
            let break_before = clipped.last().is_some_and(|prev| {
                run.break_before || first != run.first_hour || i64::from(prev.last_hour) + 1 < i64::from(first)
            });
            clipped.push(ChartRun {
                first_hour: first,
                last_hour: last,
                value: run.value,
                break_before,
            });
        }
    }
    clipped
}

fn escape_field(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '|' => out.push_str("\\p"),
            ';' => out.push_str("\\s"),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_field(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '\\' => out.push('\\'),
                'p' => out.push('|'),
                's' => out.push(';'),
                _ => return None,
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

pub fn encode_equipment_entries(entries: &[EquipmentEntry]) -> String {
    let mut out = String::from("eq:");
    for (index, item) in entries.iter().enumerate() {
        if index > 0 {
            out.push(';');
        }
        out.push_str(&item.variant.to_string());
        out.push('|');
        out.push_str(&item.amount_raw.to_string());
        out.push('|');
        if let Some(ic) = item.ic_fixed5 {
            out.push_str(&ic.to_string());
        }
        out.push('|');
        if let Some(name) = &item.name {
            out.push('1');
            out.push_str(&escape_field(name));
        } else {
            out.push('0');
        }
        out.push('|');
        if let Some(missing) = &item.name_missing {
            out.push('1');
            out.push_str(&escape_field(missing));
        } else {
            out.push('0');
        }
    }
    out
}

pub fn decode_equipment_entries(encoded: &str) -> Option<Vec<EquipmentEntry>> {
    let rest = encoded.strip_prefix("eq:")?;
    if rest.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for part in rest.split(';') {
        let mut fields = part.split('|');
        let variant = fields.next()?.parse::<u64>().ok()?;
        let amount_raw = fields.next()?.parse::<i64>().ok()?;
        let ic_raw = fields.next()?;
        let ic_fixed5 = if ic_raw.is_empty() { None } else { Some(ic_raw.parse::<i64>().ok()?) };
        let name_raw = fields.next()?;
        let name = if let Some(body) = name_raw.strip_prefix('1') {
            Some(unescape_field(body)?)
        } else if name_raw == "0" {
            None
        } else {
            return None;
        };
        let missing_raw = fields.next()?;
        let name_missing = if let Some(body) = missing_raw.strip_prefix('1') {
            Some(unescape_field(body)?)
        } else if missing_raw == "0" {
            None
        } else {
            return None;
        };
        if fields.next().is_some() {
            return None;
        }
        out.push(EquipmentEntry { variant, name, name_missing, amount_raw, ic_fixed5 });
    }
    Some(out)
}
