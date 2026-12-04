use std::collections::{HashMap, HashSet};

pub const FIXED5_SCALE: i128 = 100_000;
pub const HOUR_ORIGIN: i128 = 43_800_000;
pub const HOURS_PER_DAY: i128 = 24;
pub const DAYS_PER_YEAR: i128 = 365;
pub const GRANT_INVENTORY_INDEX: u32 = u32::MAX - 1;

pub mod modifier_kind {
    pub const TECHNOLOGY: u8 = 0;
    pub const COUNTRY_SPEED: u8 = 1;
    pub const CATEGORY_SPEED: u8 = 2;
    pub const DESIGN_TEAM: u8 = 3;
    pub const EXPERIENCE: u8 = 4;
    pub const SHARING: u8 = 5;
    pub const LICENSE: u8 = 6;
    pub const SCIENTIST: u8 = 7;
    pub const YEAR: u8 = 8;
    pub const AHEAD_FACTOR: u8 = 9;
    pub const MINIMUM_SPEED: u8 = 10;
    pub const COUNTRY_SOURCE: u8 = 11;
    pub const IDEA_SOURCE: u8 = 12;
    pub const SCRIPT_SOURCE: u8 = 13;
    pub const SCIENTIST_SOURCE: u8 = 14;
    pub const SHARING_MULTIPLIER: u8 = 15;
    pub const SHARING_MAXIMUM: u8 = 16;
    pub const MODIFIER_METADATA: u8 = 17;
    pub const SCIENTIST_CATEGORY: u8 = 18;
    pub const SHARING_MEMBER: u8 = 19;
    pub const SHARING_PREDECESSOR: u8 = 20;
    pub const SHARING_FILTER: u8 = 21;
    pub const SHARING_CATEGORY: u8 = 22;
    pub const SHARING_DOCTRINE: u8 = 23;
    pub const SHARING_MISSING_MEMBER: u8 = 24;
    pub const GRANT_COUNTER: u8 = 25;
    pub const SPEED_GRANT: u8 = 26;
    pub const COST_GRANT: u8 = 27;
    pub const GRANT_USES: u8 = 28;
    pub const GRANT_TECHNOLOGY: u8 = 29;
    pub const GRANT_CATEGORY: u8 = 30;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextState {
    Known(String),
    Partial { text: String, reason: String },
    NotRecorded(String),
}

impl TextState {
    pub fn display_text(&self) -> Option<&str> {
        match self {
            TextState::Known(text) | TextState::Partial { text, .. } => Some(text.as_str()),
            TextState::NotRecorded(_) => None,
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            TextState::Known(_) => None,
            TextState::Partial { reason, .. } | TextState::NotRecorded(reason) => Some(reason.as_str()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Estimate {
    pub remaining_days: u32,
    pub estimate_raw: i128,
    pub rounding_raw: i128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateAtHour {
    pub rate_raw: i128,
    pub penalty_raw: i128,
    pub ahead_days: i128,
    pub floored: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EstimateSource {
    Modifiers,
    FreshSpeed,
}

impl EstimateSource {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Modifiers => "modifiers",
            Self::FreshSpeed => "fresh",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "modifiers" => Some(Self::Modifiers),
            "fresh" => Some(Self::FreshSpeed),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ModifierKind {
    Country,
    Category,
    DesignTeam,
    Experience,
    License,
    Scientist,
    Applied,
    Sharing,
}

impl ModifierKind {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Country => "country",
            Self::Category => "category",
            Self::DesignTeam => "designTeam",
            Self::Experience => "experience",
            Self::License => "license",
            Self::Scientist => "scientist",
            Self::Applied => "applied",
            Self::Sharing => "sharing",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "country" => Some(Self::Country),
            "category" => Some(Self::Category),
            "designTeam" => Some(Self::DesignTeam),
            "experience" => Some(Self::Experience),
            "license" => Some(Self::License),
            "scientist" => Some(Self::Scientist),
            "applied" => Some(Self::Applied),
            "sharing" => Some(Self::Sharing),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Country => "Research speed",
            Self::Category => "Category bonus",
            Self::DesignTeam => "Design team",
            Self::Experience => "Experience",
            Self::License => "Licence",
            Self::Scientist => "Scientist",
            Self::Applied => "Applied research bonus",
            Self::Sharing => "Tech sharing",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModifierSource {
    pub token: Option<String>,
    pub name: Option<String>,
    pub raw: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModifierComponent {
    pub kind: ModifierKind,
    pub raw: i64,
    pub sources: Vec<ModifierSource>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModifierBreakdown {
    pub components: Vec<ModifierComponent>,
    pub total_bonus_raw: i64,
    pub year: i32,
    pub ahead_factor_raw: i64,
    pub minimum_speed_raw: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModifierInputRow {
    pub ordinal: u32,
    pub technology_handle: u32,
    pub kind: u8,
    pub raw: i64,
    pub auxiliary: i64,
    pub count: u32,
    pub source_id: u32,
    pub name: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotModifierInput {
    pub technology_present: u8,
    pub technology_handle: u32,
    pub speed_bonus_raw: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedBonusInput {
    pub ordinal: u32,
    pub technology_handle: u32,
    pub id: i32,
    pub resolved: u8,
    pub name: Vec<u8>,
    pub ahead_reduction_raw: i64,
    pub speed_bonus_raw: i64,
    pub cost_reduction_raw: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedBonus {
    pub id: i32,
    pub token: Option<String>,
    pub name: Option<String>,
    pub speed_bonus_raw: Option<i64>,
    pub cost_reduction_raw: Option<i64>,
    pub ahead_reduction_years_raw: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantKind {
    Speed,
    Cost,
}

impl GrantKind {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Speed => "speed",
            Self::Cost => "cost",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "speed" => Some(Self::Speed),
            "cost" => Some(Self::Cost),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantRestriction {
    pub token: String,
    pub name: Option<String>,
    pub database_index: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResearchGrant {
    pub id: i32,
    pub ordinal: u32,
    pub kind: GrantKind,
    pub token: String,
    pub name: Option<String>,
    pub uses: i32,
    pub active_claims: Option<i32>,
    pub speed_bonus_raw: Option<i64>,
    pub ahead_reduction_raw: Option<i64>,
    pub cost_reduction_raw: Option<i64>,
    pub technologies: Vec<GrantRestriction>,
    pub categories: Vec<GrantRestriction>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantInventory {
    pub next_id: Option<i32>,
    pub grants: Vec<ResearchGrant>,
    pub unavailable: Option<String>,
}

impl GrantInventory {
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self { next_id: None, grants: Vec::new(), unavailable: Some(reason.into()) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotDetail {
    pub holder_tag: String,
    pub holder_slot: u32,
    pub slot_index: u32,
    pub as_of_hour: i32,
    pub read_hour: i32,
    pub token: String,
    pub database_index: Option<i32>,
    pub technology_handle: u32,
    pub name: TextState,
    pub folder_key: Option<String>,
    pub folder_name: Option<TextState>,
    pub art_handle: Option<String>,
    pub first_observed_hour: Option<i32>,
    pub started_after_hour: Option<i32>,
    pub assignment_missing: Option<String>,
    pub progress_raw: Option<i64>,
    pub base_cost_raw: Option<i64>,
    pub progress_percent_thousandths: Option<i64>,
    pub progress_missing: Option<String>,
    pub banked_days_raw: Option<i64>,
    pub applied_days_raw: Option<i64>,
    pub saved_credit_raw: Option<i64>,
    pub speed_multiplier_raw: Option<i64>,
    pub ahead_reduction_raw: Option<i64>,
    pub rate_raw: Option<i64>,
    pub penalty_raw: Option<i64>,
    pub ahead_days: Option<i64>,
    pub floored: bool,
    pub remaining_days: Option<u32>,
    pub days_left_at_hour: Option<u32>,
    pub estimate_raw: Option<i64>,
    pub rounding_raw: Option<i64>,
    pub estimate_source: Option<EstimateSource>,
    pub estimate_missing: Option<String>,
    pub modifiers: Result<ModifierBreakdown, String>,
    pub applied_bonuses: Result<Vec<AppliedBonus>, String>,
    pub grants: GrantInventory,
}

pub fn base_cost(cost_debug: u8, cost_raw: i64, cost_scale_raw: i64) -> Option<i128> {
    let cost = if cost_debug != 0 {
        FIXED5_SCALE
    } else {
        i128::from(cost_raw).checked_mul(i128::from(cost_scale_raw))? / FIXED5_SCALE
    };
    (cost > 0 && cost <= i128::from(i64::MAX)).then_some(cost)
}

pub fn progress_percent_thousandths(progress_raw: i64, base_cost: i128) -> Option<i64> {
    if base_cost <= 0 || progress_raw < 0 {
        return None;
    }
    if i128::from(progress_raw) >= base_cost {
        return Some(100_000);
    }
    let ratio = i128::from(progress_raw).checked_mul(100_000)? / base_cost;
    i64::try_from(ratio.clamp(0, 100_000)).ok()
}

pub fn remaining_estimate(progress_raw: i64, base_cost: i128, rate: i128) -> Option<Estimate> {
    if rate <= 0 || progress_raw < 0 || base_cost <= 0 {
        return None;
    }
    let left = (base_cost - i128::from(progress_raw)).max(0);
    let remaining_days = u32::try_from((left + rate - 1) / rate).ok()?;
    let estimate_raw = (left.checked_mul(FIXED5_SCALE)? + rate - 1) / rate;
    let rounding_raw = i128::from(remaining_days).checked_mul(FIXED5_SCALE)?.checked_sub(estimate_raw)?;
    Some(Estimate { remaining_days, estimate_raw, rounding_raw })
}

pub fn days_left_at(remaining_days: u32, read_hour: i32, hour: i32) -> u32 {
    let elapsed_days = u32::try_from((i64::from(hour) - i64::from(read_hour)).max(0) / 24).unwrap_or(u32::MAX);
    remaining_days.saturating_sub(elapsed_days)
}

pub fn saved_research_credit(applied_days_raw: i64, speed_multiplier_raw: i64) -> Option<i64> {
    if applied_days_raw < 0 || speed_multiplier_raw < 0 {
        return None;
    }
    let product = i128::from(applied_days_raw).checked_mul(i128::from(speed_multiplier_raw))?;
    if product > i128::from(i64::MAX) {
        return None;
    }
    i64::try_from(product / FIXED5_SCALE).ok()
}

pub fn rate_at_hour(
    year: i32,
    ahead_factor_raw: i64,
    minimum_speed_raw: i64,
    total_bonus_raw: i64,
    ahead_reduction_raw: i64,
    hour: i32,
) -> Option<RateAtHour> {
    let reduction = i128::from(ahead_reduction_raw) * DAYS_PER_YEAR;
    let rounded = (reduction.abs() + 50_000) / FIXED5_SCALE * reduction.signum();
    let ahead_days = (i128::from(year) * DAYS_PER_YEAR - (i128::from(hour) - HOUR_ORIGIN) / HOURS_PER_DAY - rounded).max(0);
    let penalty_raw = ahead_days.checked_mul(i128::from(ahead_factor_raw))? / DAYS_PER_YEAR;
    let numerator = FIXED5_SCALE + i128::from(total_bonus_raw);
    let denominator = FIXED5_SCALE + penalty_raw;
    if denominator <= 0 {
        return None;
    }
    let raw = numerator * FIXED5_SCALE / denominator;
    let minimum = i128::from(minimum_speed_raw);
    let floored = raw < minimum;
    Some(RateAtHour { rate_raw: raw.max(minimum), penalty_raw, ahead_days, floored })
}

fn modifier_value(rows: &[&ModifierInputRow], row: &ModifierInputRow) -> Option<i64> {
    use modifier_kind as K;
    if !matches!(row.kind, K::COUNTRY_SPEED | K::COUNTRY_SOURCE | K::SHARING_MULTIPLIER | K::SCIENTIST_SOURCE) {
        return Some(row.raw);
    }
    let mut matching = rows.iter().filter(|r| r.kind == K::MODIFIER_METADATA && r.source_id == row.ordinal);
    let Some(metadata) = matching.next() else {
        return (row.raw == 0).then_some(0);
    };
    if matching.next().is_some() {
        return None;
    }
    let flags = u32::try_from(metadata.raw).ok()?;
    let eligibility = u32::try_from(metadata.auxiliary).ok()?;
    Some(if metadata.count != 0 && metadata.count & eligibility == 0 {
        0
    } else if flags & (1 << 4) != 0 {
        row.raw.clamp(0, 100_000)
    } else {
        row.raw
    })
}

fn modifier_source(row: &ModifierInputRow, raw: i64) -> ModifierSource {
    let token = (!row.name.is_empty()).then(|| String::from_utf8(row.name.clone()).ok()).flatten();
    ModifierSource { token, name: None, raw }
}

pub fn compute_modifiers(
    input: &SlotModifierInput,
    shared: &[&ModifierInputRow],
    slot: &[&ModifierInputRow],
) -> Result<ModifierBreakdown, String> {
    use modifier_kind as K;
    if input.technology_present == 0 {
        return Err("No active technology is assigned to this research slot".to_owned());
    }
    if slot.is_empty() || shared.is_empty() {
        return Err("Research speed modifiers were not recorded for this slot".to_owned());
    }
    if [shared, slot].iter().any(|rows| {
        rows.iter()
            .enumerate()
            .any(|(i, r)| r.ordinal as usize != i || r.name.len() > 512 || std::str::from_utf8(&r.name).is_err())
    }) || slot.iter().any(|r| r.technology_handle != input.technology_handle)
        || shared.iter().any(|r| r.technology_handle != 0)
    {
        return Err("Research speed modifier rows do not match this slot's assignment".to_owned());
    }
    for scope in [shared, slot] {
        for row in scope {
            let owner = |ordinal: u32| scope.get(ordinal as usize).map(|r| r.kind);
            let valid = match row.kind {
                K::MODIFIER_METADATA => matches!(
                    owner(row.source_id),
                    Some(K::COUNTRY_SPEED | K::COUNTRY_SOURCE | K::SHARING_MULTIPLIER | K::SCIENTIST_SOURCE)
                ),
                K::SHARING_MEMBER | K::SHARING_MISSING_MEMBER | K::SHARING_FILTER => owner(row.count) == Some(K::SHARING),
                K::SHARING_PREDECESSOR => owner(row.count) == Some(K::SHARING_MEMBER),
                _ => true,
            };
            if !valid {
                return Err("Research speed modifier metadata references an unexpected parent row".to_owned());
            }
        }
    }
    let unique = |rows: &[&ModifierInputRow], kind: u8, what: &str| -> Result<i64, String> {
        let mut matching = rows.iter().filter(|r| r.kind == kind);
        let row = matching.next().ok_or_else(|| format!("Research modifier operand ({what}) was not recorded"))?;
        if matching.next().is_some() {
            return Err(format!("Research modifier operand ({what}) was recorded more than once"));
        }
        Ok(row.raw)
    };
    if unique(slot, K::TECHNOLOGY, "technology handle")? != i64::from(input.technology_handle) {
        return Err("Research modifier rows name a different technology handle than the slot".to_owned());
    }
    let year = i32::try_from(unique(slot, K::YEAR, "base year")?).map_err(|_| "Research base year is outside its native range".to_owned())?;
    let ahead_factor_raw = unique(shared, K::AHEAD_FACTOR, "ahead-of-time factor")?;
    let minimum_speed_raw = unique(shared, K::MINIMUM_SPEED, "minimum research speed")?;
    let sharing_maximum = unique(shared, K::SHARING_MAXIMUM, "tech sharing maximum")?;
    if sharing_maximum < 0 {
        return Err("Tech sharing maximum is negative".to_owned());
    }
    let effective = |rows: &[&ModifierInputRow], kind: u8, what: &str| -> Result<i64, String> {
        let mut matching = rows.iter().filter(|r| r.kind == kind);
        let row = matching.next().ok_or_else(|| format!("Research modifier operand ({what}) was not recorded"))?;
        if matching.next().is_some() {
            return Err(format!("Research modifier operand ({what}) was recorded more than once"));
        }
        modifier_value(rows, row).ok_or_else(|| format!("Research modifier metadata ({what}) was not recorded"))
    };
    let sharing_multiplier = effective(shared, K::SHARING_MULTIPLIER, "tech sharing multiplier")?;
    let scientist_count = usize::try_from(unique(slot, K::SCIENTIST, "scientist bonus count")?)
        .map_err(|_| "Scientist bonus count is negative".to_owned())?;
    let scientist_rows: Vec<_> = slot.iter().filter(|r| r.kind == K::SCIENTIST_CATEGORY).collect();
    if scientist_rows.len() != scientist_count {
        return Err("Scientist research bonus categories do not match the recorded count".to_owned());
    }
    let scientist = i64::try_from(scientist_rows.iter().map(|r| i128::from(r.raw)).sum::<i128>())
        .map_err(|_| "Scientist research bonus overflowed fixed range".to_owned())?;

    let mut sharing_sources = Vec::new();
    let mut sharing = 0_i128;
    let mut groups = Vec::new();
    let mut members_of = HashMap::<u32, Vec<&ModifierInputRow>>::new();
    let mut filters_of = HashMap::<u32, Vec<&ModifierInputRow>>::new();
    let mut categories = HashSet::<(u32, &[u8])>::new();
    let mut predecessor_rows = HashMap::<u32, Vec<&ModifierInputRow>>::new();
    for &row in slot {
        match row.kind {
            K::SHARING => groups.push(row),
            K::SHARING_MEMBER | K::SHARING_MISSING_MEMBER => members_of.entry(row.count).or_default().push(row),
            K::SHARING_FILTER => filters_of.entry(row.count).or_default().push(row),
            K::SHARING_CATEGORY => {
                categories.insert((row.source_id, row.name.as_slice()));
            }
            K::SHARING_PREDECESSOR => {
                u32::try_from(row.raw).map_err(|_| "Tech sharing predecessor value is outside its native width".to_owned())?;
                predecessor_rows.entry(row.count).or_default().push(row);
            }
            _ => {}
        }
    }
    let doctrine = if groups.is_empty() {
        0
    } else {
        u8::try_from(unique(slot, K::SHARING_DOCTRINE, "tech sharing doctrine flag")?)
            .map_err(|_| "Tech sharing doctrine flag is outside its native width".to_owned())?
    };
    for row in &groups {
        let members = members_of.get(&row.ordinal).map_or(&[][..], Vec::as_slice);
        if members.len() != row.count as usize {
            return Err("Tech sharing group member rows do not match the recorded member count".to_owned());
        }
        let mut contributors = 0_u32;
        for member in members {
            i32::try_from(member.raw).map_err(|_| "Tech sharing member level is outside its native width".to_owned())?;
            i32::try_from(member.auxiliary).map_err(|_| "Tech sharing required level is outside its native width".to_owned())?;
            let predecessors = predecessor_rows.get(&member.ordinal).map_or(&[][..], Vec::as_slice);
            if member.kind == K::SHARING_MEMBER
                && member.raw >= member.auxiliary
                && (predecessors.is_empty() || predecessors.iter().any(|p| p.raw != 6 && p.raw != 1))
            {
                contributors += 1;
            }
        }
        let filters = filters_of.get(&row.ordinal).map_or(&[][..], Vec::as_slice);
        let matches = filters.is_empty() || filters.iter().any(|f| categories.contains(&(f.source_id, f.name.as_slice())));
        let contribution = ((i128::from(row.raw) + i128::from(row.auxiliary))
            .checked_mul(i128::from(contributors))
            .and_then(|v| v.checked_mul(FIXED5_SCALE + i128::from(sharing_multiplier)))
            .ok_or_else(|| "Tech sharing contribution overflowed".to_owned())?
            / FIXED5_SCALE)
            .clamp(0, i128::from(sharing_maximum));
        let contribution = if doctrine == 0 && matches { contribution } else { 0 };
        sharing += contribution;
        let contrib_i64 = i64::try_from(contribution).map_err(|_| "Tech sharing contribution overflowed i64".to_owned())?;
        sharing_sources.push(modifier_source(row, contrib_i64));
    }
    sharing = sharing.clamp(0, i128::from(sharing_maximum));
    let sharing_i64 = i64::try_from(sharing).map_err(|_| "Tech sharing total overflowed i64".to_owned())?;

    let mut components = Vec::with_capacity(8);
    let country_speed = effective(shared, K::COUNTRY_SPEED, "country research speed")?;
    let category_speed = unique(slot, K::CATEGORY_SPEED, "category speed")?;
    let design_team = unique(slot, K::DESIGN_TEAM, "design team speed")?;
    let experience = unique(slot, K::EXPERIENCE, "experience speed")?;
    let license = unique(slot, K::LICENSE, "licence speed")?;
    for (kind, raw, source_kinds, source_rows) in [
        (ModifierKind::Country, country_speed, &[K::COUNTRY_SOURCE][..], shared),
        (ModifierKind::Category, category_speed, &[K::IDEA_SOURCE, K::SCRIPT_SOURCE][..], slot),
        (ModifierKind::DesignTeam, design_team, &[][..], slot),
        (ModifierKind::Experience, experience, &[][..], slot),
        (ModifierKind::License, license, &[][..], slot),
        (ModifierKind::Scientist, scientist, &[K::SCIENTIST_SOURCE][..], slot),
        (ModifierKind::Applied, input.speed_bonus_raw, &[][..], slot),
    ] {
        let mut sources = Vec::new();
        for &r in source_rows.iter().filter(|r| source_kinds.contains(&r.kind)) {
            let value = modifier_value(source_rows, r)
                .ok_or_else(|| format!("Research modifier source metadata ({}) was not recorded", kind.label()))?;
            sources.push(modifier_source(r, value));
        }
        components.push(ModifierComponent { kind, raw, sources });
    }
    components.push(ModifierComponent { kind: ModifierKind::Sharing, raw: sharing_i64, sources: sharing_sources });
    let total = components
        .iter()
        .try_fold(0_i128, |sum, c| sum.checked_add(i128::from(c.raw)))
        .and_then(|v| i64::try_from(v).ok())
        .ok_or_else(|| "Total research speed bonus overflowed fixed range".to_owned())?;
    Ok(ModifierBreakdown { components, total_bonus_raw: total, year, ahead_factor_raw, minimum_speed_raw })
}

pub fn attribute_applied_bonuses(
    expected_count: u32,
    technology_handle: u32,
    rows: &[AppliedBonusInput],
) -> Result<Vec<AppliedBonus>, String> {
    let matching: Vec<&AppliedBonusInput> = rows.iter().filter(|r| r.technology_handle == technology_handle).collect();
    if matching.len() != expected_count as usize {
        return Err(format!(
            "Applied research bonuses were not attributed completely (recorded {}, expected {expected_count})",
            matching.len()
        ));
    }
    if matching.iter().enumerate().any(|(at, r)| r.ordinal as usize != at || r.resolved > 1 || r.name.len() > 512) {
        return Err("Applied research bonus rows are malformed for this slot".to_owned());
    }
    Ok(matching
        .into_iter()
        .map(|row| {
            let resolved = row.resolved != 0;
            AppliedBonus {
                id: row.id,
                token: resolved.then(|| std::str::from_utf8(&row.name).ok().map(str::to_owned)).flatten(),
                name: None,
                speed_bonus_raw: resolved.then_some(row.speed_bonus_raw),
                cost_reduction_raw: resolved.then_some(row.cost_reduction_raw).flatten(),
                ahead_reduction_years_raw: resolved.then_some(row.ahead_reduction_raw),
            }
        })
        .collect())
}

pub fn assemble_grants(
    selected: &[&ModifierInputRow],
    mut spell_token: impl FnMut(u32) -> Result<String, String>,
) -> Result<GrantInventory, String> {
    use modifier_kind as K;
    let mut counters = selected.iter().filter(|row| row.kind == K::GRANT_COUNTER);
    let counter = counters.next().ok_or_else(|| "Research grant inventory is not recorded".to_owned())?;
    if counters.next().is_some() {
        return Err("Research grant inventory has multiple country counters".to_owned());
    }
    let next_id = i32::try_from(counter.raw).map_err(|_| "Research grant counter is outside its signed width".to_owned())?;
    let mut grants = Vec::new();
    let mut parents = selected.iter().enumerate().filter(|(_, row)| matches!(row.kind, K::SPEED_GRANT | K::COST_GRANT)).peekable();
    while let Some((position, row)) = parents.next() {
        let end = parents.peek().map_or(selected.len(), |(next, _)| *next);
        let children = &selected[position + 1..end];
        let cost = row.kind == K::COST_GRANT;
        let own = |value: &&&ModifierInputRow, kind: u8| value.kind == kind && value.source_id == row.source_id && value.count == u32::from(cost);
        let mut usage = children.iter().filter(|value| own(value, K::GRANT_USES));
        let usage_row = usage.next().ok_or_else(|| "Research grant uses are not recorded".to_owned())?;
        if usage.next().is_some() {
            return Err("Research grant has multiple use records".to_owned());
        }
        let mut restrictions = |kind: u8| -> Result<Vec<GrantRestriction>, String> {
            children
                .iter()
                .filter(|value| own(value, kind))
                .map(|value| {
                    let token_id = u32::try_from(value.raw).map_err(|_| "Research grant token is outside its native width".to_owned())?;
                    let spelling = spell_token(token_id)?;
                    let database_index = if kind == K::GRANT_TECHNOLOGY {
                        Some(i32::try_from(value.auxiliary).map_err(|_| "Research grant technology index is outside its native width".to_owned())?)
                    } else {
                        None
                    };
                    Ok(GrantRestriction { token: spelling, name: None, database_index })
                })
                .collect()
        };
        let technologies = restrictions(K::GRANT_TECHNOLOGY)?;
        let categories = restrictions(K::GRANT_CATEGORY)?;
        let spelling = String::from_utf8(row.name.clone()).map_err(|_| "Research grant name has invalid text".to_owned())?;
        grants.push(ResearchGrant {
            id: row.source_id as i32,
            ordinal: row.count,
            kind: if cost { GrantKind::Cost } else { GrantKind::Speed },
            token: spelling,
            name: None,
            uses: i32::try_from(usage_row.raw).map_err(|_| "Research grant uses are outside their signed width".to_owned())?,
            active_claims: if cost {
                None
            } else {
                Some(i32::try_from(usage_row.auxiliary).map_err(|_| "Research grant claims are outside their signed width".to_owned())?)
            },
            speed_bonus_raw: (!cost).then_some(row.raw),
            ahead_reduction_raw: (!cost).then_some(row.auxiliary),
            cost_reduction_raw: cost.then_some(row.raw),
            technologies,
            categories,
        });
    }
    Ok(GrantInventory { next_id: Some(next_id), grants, unavailable: None })
}

pub fn parse_slot_subject(subject: &str) -> Option<(&str, u32, u32)> {
    let (holder, slot_part) = subject.split_once("/s/")?;
    let (tag, holder_slot) = holder.rsplit_once('#')?;
    if tag.is_empty() {
        return None;
    }
    Some((tag, holder_slot.parse().ok()?, slot_part.parse().ok()?))
}

pub fn format_fixed5(raw: i64, precision: u32) -> String {
    let scale = 10_i128.pow(precision);
    let mag = i128::from(raw).abs();
    let rounded = (mag * scale + 50_000) / FIXED5_SCALE;
    let whole = rounded / scale;
    let frac = rounded % scale;
    let sign = if raw < 0 && rounded != 0 { "\u{2212}" } else { "" };
    if precision == 0 || frac == 0 {
        return format!("{sign}{whole}");
    }
    let width = precision as usize;
    let padded = format!("{frac:0width$}");
    let trimmed = padded.trim_end_matches('0');
    format!("{sign}{whole}.{trimmed}")
}

pub fn format_percent_fixed5(raw: i64) -> String {
    let scaled = i128::from(raw).saturating_mul(100);
    let rounded = (scaled.abs() * 10 + 50_000) / FIXED5_SCALE;
    let whole = rounded / 10;
    let frac = rounded % 10;
    let sign = if raw < 0 && rounded != 0 { "\u{2212}" } else { "" };
    if frac == 0 { format!("{sign}{whole}%") } else { format!("{sign}{whole}.{frac}%") }
}

pub fn format_signed_percent_fixed5(raw: i64) -> String {
    let text = format_percent_fixed5(raw);
    if raw > 0 && !text.starts_with('+') && !text.starts_with('\u{2212}') {
        format!("+{text}")
    } else {
        text
    }
}

pub fn format_days_fixed5(raw: i64) -> String {
    let num = format_fixed5(raw, 1);
    if num == "1" { format!("{num} day") } else { format!("{num} days") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use modifier_kind as K;

    fn mod_row(ordinal: u32, handle: u32, kind: u8, raw: i64) -> ModifierInputRow {
        ModifierInputRow { ordinal, technology_handle: handle, kind, raw, auxiliary: 0, count: 0, source_id: 0, name: Vec::new() }
    }

    fn sample_modifiers() -> (SlotModifierInput, Vec<ModifierInputRow>, Vec<ModifierInputRow>) {
        let input = SlotModifierInput { technology_present: 1, technology_handle: 22, speed_bonus_raw: 10_000 };
        let slot = vec![
            mod_row(0, 22, K::TECHNOLOGY, 22),
            mod_row(1, 22, K::YEAR, 1938),
            mod_row(2, 22, K::CATEGORY_SPEED, -10_000),
            mod_row(3, 22, K::DESIGN_TEAM, 5_000),
            mod_row(4, 22, K::EXPERIENCE, 0),
            mod_row(5, 22, K::LICENSE, 0),
            mod_row(6, 22, K::SCIENTIST, 0),
        ];
        let mut shared = vec![
            mod_row(0, 0, K::COUNTRY_SPEED, 25_000),
            mod_row(1, 0, K::AHEAD_FACTOR, 200_000),
            mod_row(2, 0, K::MINIMUM_SPEED, 10_000),
            mod_row(3, 0, K::SHARING_MAXIMUM, 50_000),
            mod_row(4, 0, K::SHARING_MULTIPLIER, 100_000),
        ];
        for (idx, source_id) in [0u32, 4u32].into_iter().enumerate() {
            shared.push(ModifierInputRow {
                ordinal: 5 + idx as u32,
                technology_handle: 0,
                kind: K::MODIFIER_METADATA,
                raw: 0,
                auxiliary: 0,
                count: 0,
                source_id,
                name: Vec::new(),
            });
        }
        (input, shared, slot)
    }

    #[test]
    fn rate_penalty_estimate_and_credit_follow_exact_fixed5_rules() {
        assert_eq!(base_cost(0, 100_000, 100_000), Some(100_000));
        assert_eq!(base_cost(1, 0, 0), Some(100_000));
        assert_eq!(base_cost(0, 0, 100_000), None);
        assert_eq!(progress_percent_thousandths(40_000, 100_000), Some(40_000));
        assert_eq!(progress_percent_thousandths(-1, 100_000), None);

        let est = remaining_estimate(40_000, 100_000, 40_000).unwrap();
        assert_eq!(est.remaining_days, 2);
        assert_eq!(est.estimate_raw, 150_000);
        assert_eq!(est.rounding_raw, 50_000);
        assert_eq!(days_left_at(2, 0, 24), 1);
        assert_eq!(days_left_at(2, 0, 72), 0);

        assert_eq!(saved_research_credit(300_000, 120_000), Some(360_000));
        assert_eq!(saved_research_credit(-1, 100_000), None);

        let epoch_hour = (HOUR_ORIGIN + 1937 * 8760) as i32;
        let r0 = rate_at_hour(1938, 200_000, 10_000, 20_000, 0, epoch_hour).unwrap();
        assert_eq!(r0.rate_raw, 40_000);
        assert_eq!(r0.ahead_days, 365);
        assert_eq!(r0.penalty_raw, 200_000);
        assert!(!r0.floored);
        let r_reduced = rate_at_hour(1938, 200_000, 10_000, 20_000, 100_000, epoch_hour).unwrap();
        assert_eq!(r_reduced.rate_raw, 120_000);
        assert_eq!(r_reduced.ahead_days, 0);
        let r_floored = rate_at_hour(1938, 200_000, 10_000, -250_000, 0, epoch_hour).unwrap();
        assert_eq!(r_floored.rate_raw, 10_000);
        assert!(r_floored.floored);
    }

    #[test]
    fn compute_modifiers_attributes_components_and_refuses_absent_operands() {
        let (input, shared, slot) = sample_modifiers();
        let s_refs: Vec<&ModifierInputRow> = shared.iter().collect();
        let l_refs: Vec<&ModifierInputRow> = slot.iter().collect();
        let b = compute_modifiers(&input, &s_refs, &l_refs).unwrap();
        assert_eq!(b.total_bonus_raw, 30_000);
        assert_eq!(b.year, 1938);
        assert_eq!(b.components.len(), 8);
        assert_eq!(b.components.iter().find(|c| c.kind == ModifierKind::Applied).unwrap().raw, 10_000);

        assert!(compute_modifiers(&input, &[], &l_refs).unwrap_err().contains("not recorded"));
        let mut broken = slot.clone();
        broken[0].technology_handle = 99;
        let b_refs: Vec<&ModifierInputRow> = broken.iter().collect();
        assert!(compute_modifiers(&input, &s_refs, &b_refs).is_err());
    }

    #[test]
    fn applied_bonuses_and_grants_validate_counts_and_keep_missing_reasons() {
        let bonuses = vec![
            AppliedBonusInput {
                ordinal: 0,
                technology_handle: 22,
                id: 7,
                resolved: 1,
                name: b"zz_bonus_fast".to_vec(),
                ahead_reduction_raw: 100_000,
                speed_bonus_raw: 50_000,
                cost_reduction_raw: Some(25_000),
            },
        ];
        let attributed = attribute_applied_bonuses(1, 22, &bonuses).unwrap();
        assert_eq!(attributed.len(), 1);
        assert_eq!(attributed[0].token.as_deref(), Some("zz_bonus_fast"));
        assert_eq!(attributed[0].speed_bonus_raw, Some(50_000));
        assert!(attribute_applied_bonuses(2, 22, &bonuses).unwrap_err().contains("expected 2"));

        let grant_rows = [
            ModifierInputRow { ordinal: 0, technology_handle: 0, kind: K::GRANT_COUNTER, raw: 5, auxiliary: 0, count: 0, source_id: 0, name: Vec::new() },
            ModifierInputRow { ordinal: 1, technology_handle: 0, kind: K::SPEED_GRANT, raw: 50_000, auxiliary: 100_000, count: 0, source_id: 3, name: b"zz_speed_grant".to_vec() },
            ModifierInputRow { ordinal: 2, technology_handle: 0, kind: K::GRANT_USES, raw: 2, auxiliary: 1, count: 0, source_id: 3, name: Vec::new() },
            ModifierInputRow { ordinal: 3, technology_handle: 0, kind: K::GRANT_TECHNOLOGY, raw: 41, auxiliary: 22, count: 0, source_id: 3, name: Vec::new() },
        ];
        let refs: Vec<&ModifierInputRow> = grant_rows.iter().collect();
        let inv = assemble_grants(&refs, |id| Ok(format!("zz_tok_{id}"))).unwrap();
        assert_eq!(inv.next_id, Some(5));
        assert_eq!(inv.grants.len(), 1);
        assert_eq!(inv.grants[0].technologies[0].token, "zz_tok_41");
        assert!(assemble_grants(&refs[1..], |_| Ok(String::new())).unwrap_err().contains("not recorded"));
    }

    #[test]
    fn slot_subject_and_formatting_helpers_round_trip() {
        assert_eq!(parse_slot_subject("KQA#0/s/2"), Some(("KQA", 0, 2)));
        assert_eq!(parse_slot_subject("KQA#0"), None);
        assert_eq!(format_fixed5(150_000, 1), "1.5");
        assert_eq!(format_fixed5(100_000, 1), "1");
        assert_eq!(format_signed_percent_fixed5(25_000), "+25%");
        assert_eq!(format_signed_percent_fixed5(-10_500), "\u{2212}10.5%");
        assert_eq!(format_days_fixed5(100_000), "1 day");
        assert_eq!(format_days_fixed5(250_000), "2.5 days");
    }
}
