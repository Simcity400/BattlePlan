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

fn merge_side_equipment(entries: &[EquipmentEntry]) -> (Vec<MergedDesignLoss>, usize) {
    let mut by_name: BTreeMap<String, MergedDesignLoss> = BTreeMap::new();
    for item in entries {
        let label = item.name.as_deref().unwrap_or(DESIGN_NAME_MISSING).to_owned();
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

    pub fn equipment_at(&self, local_hour: i32, settled: bool, as_of: i32) -> Option<EquipmentAt> {
        let reach = if settled { as_of } else { local_hour.min(as_of) };
        let read = latest_read(&self.reads, reach)?;
        let mut zero_counts = [0usize; 2];
        let mut sides: [Result<Vec<MergedDesignLoss>, String>; 2] = [Ok(Vec::new()), Ok(Vec::new())];
        for side in 0..2 {
            sides[side] = match &read.equipment[side] {
                Ok(entries) => {
                    let (merged, zeros) = merge_side_equipment(entries);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_course() -> LandBattleCourse {
        LandBattleCourse {
            key: LandBattleKey { combat: 42, start_hour: 100, result_only_hour: None },
            start_hour: 100,
            start_exact: true,
            end_hour: Some(120),
            end_seen: true,
            end_missing: None,
            province: Some(9),
            place: Some("Alton".to_owned()),
            place_missing: None,
            terrain: Some("Mod Hills".to_owned()),
            terrain_missing: None,
            result: BattleResult::AttackerWon,
            result_missing: None,
            final_countries: [vec![1], vec![2]],
            final_countries_unknown: [false, false],
            peak_divisions: [Some(6), Some(4)],
            men_missing: None,
            ic_missing: None,
            runs: vec![
                CourseRun {
                    first_hour: 100,
                    last_hour: 105,
                    divisions: [Some(4), Some(3)],
                    men: [Ok(40_000), Ok(30_000)],
                    countries: [vec![1], vec![2]],
                    countries_unknown: [false, false],
                },
                CourseRun {
                    first_hour: 110,
                    last_hour: 119,
                    divisions: [Some(6), Some(4)],
                    men: [Ok(58_000), Err(MEN_PARTIAL_REASON.to_owned())],
                    countries: [vec![1, 3], vec![2]],
                    countries_unknown: [false, true],
                },
            ],
            reads: vec![
                LossRead {
                    hour: 102,
                    terminal: false,
                    manpower: [Ok(500), Ok(800)],
                    ic_fixed5: [Ok(250_000), Ok(400_000)],
                    equipment: [
                        Ok(vec![
                            EquipmentEntry { variant: 10, name: Some("Korr Rifle".to_owned()), name_missing: None, amount_raw: 1_200_000, ic_fixed5: Some(150_000) },
                            EquipmentEntry { variant: 11, name: Some("Korr Rifle".to_owned()), name_missing: None, amount_raw: 800_000, ic_fixed5: Some(100_000) },
                            EquipmentEntry { variant: 12, name: Some("Zero Gun".to_owned()), name_missing: None, amount_raw: 0, ic_fixed5: Some(0) },
                        ]),
                        Ok(vec![EquipmentEntry { variant: 20, name: None, name_missing: Some("Unnamed variant".to_owned()), amount_raw: 500_000, ic_fixed5: Some(400_000) }]),
                    ],
                },
                LossRead {
                    hour: 120,
                    terminal: true,
                    manpower: [Ok(1_250), Ok(2_100)],
                    ic_fixed5: [Ok(600_000), Ok(900_000)],
                    equipment: [
                        Ok(vec![EquipmentEntry { variant: 10, name: Some("Korr Rifle".to_owned()), name_missing: None, amount_raw: 3_000_000, ic_fixed5: Some(600_000) }]),
                        Ok(vec![EquipmentEntry { variant: 20, name: Some("Bex Mortar".to_owned()), name_missing: None, amount_raw: 1_500_000, ic_fixed5: Some(900_000) }]),
                    ],
                },
            ],
            progress: vec![
                ProgressRead { hour: 100, attacker: Ok(40_000) },
                ProgressRead { hour: 103, attacker: Err("Progress not recorded: participant 7 has no Divisions row".to_owned()) },
                ProgressRead { hour: 104, attacker: Ok(55_000) },
                ProgressRead { hour: 112, attacker: Ok(60_000) },
            ],
            gaps: vec![HourSpan { first: 106, last: 109 }],
        }
    }

    #[test]
    fn ic_fixed5_arithmetic_withholds_missing_costs_and_formats_exact_values() {
        assert_eq!(design_ic_fixed5(250_000, 120_000), Some(300_000));
        assert_eq!(design_ic_fixed5(0, 120_000), Some(0));
        assert_eq!(total_ic_fixed5(&[(0, None), (200_000, Some(50_000))]), Some(100_000));
        assert_eq!(total_ic_fixed5(&[(100_000, None), (200_000, Some(50_000))]), None);
        assert_eq!(format_whole_fixed5(250_000), "3");
        assert_eq!(format_whole_fixed5(249_999), "2");
        assert_eq!(format_exact_fixed5(250_000), "2.5");
        assert_eq!(format_exact_fixed5(100_000), "1");
        assert_eq!(format_exact_fixed5(123_450), "1.2345");
    }

    #[test]
    fn crossed_gaps_break_charts_and_withhold_figures_and_result_at_gap_hours() {
        let course = sample_course();
        let span = HourSpan::new(100, 120);
        assert!(!course.settled(107, span, 200));
        let gap_figs = course.figures_at(107, false, 200, |h| format!("h{h}"));
        assert_eq!(gap_figs[0].divisions, Figure::Missing(NOT_AT_THIS_HOUR.to_owned()));
        assert_eq!(gap_figs[0].casualties, Figure::Missing(NOT_AT_THIS_HOUR.to_owned()));
        assert_eq!(course.result_at(107, false), ResultAt::Gap { reason: GAP_RESULT_REASON.to_owned() });
        assert_eq!(course.countries_at(107, false)[0].missing_reason.as_deref(), Some(COUNTRIES_GAP));

        let divs = course.division_series(120);
        assert_eq!(divs[0].len(), 2);
        assert!(!divs[0][0].break_before);
        assert!(divs[0][1].break_before);
        assert_eq!((divs[0][0].first_hour, divs[0][0].last_hour, divs[0][0].value), (100, 105, 4));
        assert_eq!((divs[0][1].first_hour, divs[0][1].last_hour, divs[0][1].value), (110, 119, 6));

        let cas = course.casualty_series(120);
        assert_eq!(cas[0].len(), 3);
        assert_eq!((cas[0][0].first_hour, cas[0][0].last_hour, cas[0][0].value, cas[0][0].break_before), (102, 105, 500, false));
        assert_eq!((cas[0][1].first_hour, cas[0][1].last_hour, cas[0][1].value, cas[0][1].break_before), (110, 119, 500, true));
        assert_eq!((cas[0][2].first_hour, cas[0][2].last_hour, cas[0][2].value, cas[0][2].break_before), (120, 120, 1_250, false));

        let progress: Vec<_> = course.progress_series(120).into_iter().map(|run| (run.first_hour, run.last_hour, run.value, run.break_before)).collect();
        assert_eq!(progress, [(100, 102, 40_000, false), (104, 105, 55_000, true), (110, 111, 55_000, true), (112, 119, 60_000, false)]);
        assert_eq!(course.progress_at(103, 200), Figure::Missing("Progress not recorded: participant 7 has no Divisions row".to_owned()));
        assert_eq!(course.progress_at(107, 200), Figure::Missing(NOT_AT_THIS_HOUR.to_owned()));
        assert_eq!(course.progress_at(111, 200), Figure::Known { value: 55_000, so_far: false });
        assert_eq!(course.progress_at(115, 111), Figure::Known { value: 55_000, so_far: false });
        assert_eq!(course.progress_at(120, 200), Figure::Missing(NOT_AT_THIS_HOUR.to_owned()));
        assert_eq!(LandBattleCourse { progress: Vec::new(), ..sample_course() }.progress_at(101, 200), Figure::Missing(PROGRESS_NOT_RECORDED.to_owned()));

        assert_eq!(course.missing_spans(100, 119), vec![HourSpan { first: 106, last: 109 }]);
    }

    #[test]
    fn terminal_proof_and_local_date_isolation_separate_live_so_far_from_final_losses() {
        let course = sample_course();
        let span = HourSpan::new(100, 120);

        let early = course.figures_at(101, false, 200, |h| format!("h{h}"));
        assert_eq!(early[0].divisions, Figure::Known { value: 4, so_far: false });
        assert_eq!(early[0].casualties, Figure::Missing("Casualties not recorded until h102".to_owned()));

        let mid = course.figures_at(112, false, 200, |h| format!("h{h}"));
        assert_eq!(mid[0].casualties, Figure::Known { value: 500, so_far: true });
        assert_eq!(mid[1].men, Figure::Missing(MEN_PARTIAL_REASON.to_owned()));
        assert_eq!(course.result_at(112, false), ResultAt::UnderWay);

        assert!(course.settled(120, span, 200));
        let final_figs = course.figures_at(120, true, 200, |h| format!("h{h}"));
        assert_eq!(final_figs[0].casualties, Figure::Known { value: 1_250, so_far: false });
        assert_eq!(final_figs[1].ic_fixed5, Figure::Known { value: 900_000, so_far: false });
        assert_eq!(course.result_at(120, true), ResultAt::AttackerWon);

        let eq_mid = course.equipment_at(112, false, 200).unwrap();
        assert!(!eq_mid.terminal);
        assert_eq!(eq_mid.zero_counts, [1, 0]);
        let atk = eq_mid.sides[0].as_ref().unwrap();
        assert_eq!(atk.len(), 1);
        assert_eq!((atk[0].name.as_str(), atk[0].amount_raw, atk[0].ic_fixed5, atk[0].designs), ("Korr Rifle", 2_000_000, Some(250_000), 2));

        let eq_final = course.equipment_at(120, true, 200).unwrap();
        assert!(eq_final.terminal);
        assert_eq!(eq_final.sides[0].as_ref().unwrap()[0].amount_raw, 3_000_000);
    }

    #[test]
    fn equipment_codec_round_trips_empty_and_escaped_names() {
        assert_eq!(decode_equipment_entries(&encode_equipment_entries(&[])), Some(Vec::new()));
        let entries = vec![
            EquipmentEntry { variant: 7, name: Some("A|B;C\\D".to_owned()), name_missing: None, amount_raw: 123_456, ic_fixed5: Some(78_900) },
            EquipmentEntry { variant: 8, name: None, name_missing: Some("missing;because|of\\test".to_owned()), amount_raw: 50_000, ic_fixed5: None },
        ];
        let encoded = encode_equipment_entries(&entries);
        assert_eq!(decode_equipment_entries(&encoded), Some(entries));
    }
}
