use std::cmp::Ordering;

use dataset::army::PART;
use dataset::rows::reason;
use dataset::{ART, COMPOSITION, NAME, PAINT, State, TAG};
use widget_data::model::{Cell, Paint, RowKey, Table};
use widget_data::{Art, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub use views::army_size::DETAIL;

pub const EMPTY_FORCE: &str = "No battalions";
pub const COUNTRY_ABSENT: &str = "This country does not exist at this date.";
pub const NO_TOTALS_FOR_COUNTRY: &str = "The recording holds no army totals for this country at this hour.";
pub const COUNTRY_NOT_RECORDED: &str = "Country name not recorded";
pub const MEASURE_NOT_RECORDED: &str = "This army measure was not recorded at this hour.";
pub const UNRESOLVED_PART: &str = "The unit group could not be resolved from the recording's content; battalions remain counted.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArmyMeasure {
    #[default]
    Battalions,
    Support,
    Manpower,
    Divisions,
    Strength,
    Equipment,
}

impl ArmyMeasure {
    pub const ALL: [Self; 6] = [Self::Battalions, Self::Support, Self::Manpower, Self::Divisions, Self::Strength, Self::Equipment];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Battalions => "battalions",
            Self::Support => "support",
            Self::Manpower => "manpower",
            Self::Divisions => "divisions",
            Self::Strength => "strength",
            Self::Equipment => "equipment",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "support" => Self::Support,
            "manpower" => Self::Manpower,
            "divisions" => Self::Divisions,
            "strength" => Self::Strength,
            "equipment" => Self::Equipment,
            _ => Self::Battalions,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Battalions => "Line Battalions",
            Self::Support => "Support Companies",
            Self::Manpower => "Fielded Manpower",
            Self::Divisions => "Divisions",
            Self::Strength => "Strength",
            Self::Equipment => "Equipment Value",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Battalions => "Battalions",
            Self::Support => "Support",
            Self::Manpower => "Manpower",
            Self::Divisions => "Divisions",
            Self::Strength => "Strength",
            Self::Equipment => "Equipment",
        }
    }

    pub fn parts_heading(self) -> &'static str {
        match self {
            Self::Battalions => "Line Battalions By Unit Group",
            Self::Support => "Support Companies By Unit Group",
            Self::Equipment => "Equipment Value By Type",
            Self::Manpower | Self::Divisions | Self::Strength => "Parts",
        }
    }

    pub fn has_parts(self) -> bool {
        matches!(self, Self::Battalions | Self::Support | Self::Equipment)
    }

    pub fn parts(self) -> &'static str {
        dataset::army::PARTS_OF.iter().find(|(measure, _)| *measure == self.as_str()).map_or("none", |(_, parts)| parts)
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::Battalions => "Battalions",
            Self::Support => "Companies",
            Self::Manpower => "Manpower",
            Self::Divisions => "Divisions",
            Self::Strength => "Strength",
            Self::Equipment => "IC",
        }
    }

    pub fn format(self) -> Format {
        match self {
            Self::Strength => Format::Number(NumberFormat::new(2)),
            Self::Battalions | Self::Support | Self::Manpower | Self::Divisions | Self::Equipment => Format::Integer,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArmyScope {
    #[default]
    Owner,
    Host,
}

impl ArmyScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Host => "host",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "host" => Self::Host,
            _ => Self::Owner,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Owner => "Owned forces",
            Self::Host => "Hosted forces",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Owner => "Owner",
            Self::Host => "Host",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Owner => Self::Host,
            Self::Host => Self::Owner,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ArmyMeasureReading {
    pub measure: ArmyMeasure,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ArmyPartRow {
    pub key: String,
    pub label: String,
    pub paint: Option<Paint>,
    pub value: Value,
    pub share_permille: Option<u32>,
    pub unresolved: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ArmyForceState {
    Recorded,
    EmptyForce,
    NoTotalsForCountry,
    AbsentCountry,
    AmbiguousHolder(String),
    Refused(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ArmySizeDetail {
    pub subject: String,
    pub tag: String,
    pub hour: i32,
    pub measure: ArmyMeasure,
    pub scope: ArmyScope,
    pub country_name: TextValue,
    pub country_paint: Option<Paint>,
    pub country_art: Option<Art>,
    pub state: ArmyForceState,
    pub measures: [ArmyMeasureReading; 6],
    pub parts_missing: Option<String>,
    pub parts: Vec<ArmyPartRow>,
}

impl ArmySizeDetail {
    pub fn chosen(&self) -> &ArmyMeasureReading {
        self.measures.iter().find(|m| m.measure == self.measure).unwrap_or(&self.measures[0])
    }

    pub fn title(&self) -> String {
        let who = self.country_name.text().map(|t| t.as_str()).unwrap_or(self.tag.as_str());
        if who.is_empty() { "Army breakdown".to_owned() } else { format!("{who} · Army breakdown") }
    }
}

pub fn tag_of_subject(subject: &str) -> &str {
    subject.split_once('#').map_or(subject, |(tag, _)| tag)
}

enum Lookup {
    Row(usize),
    Absent,
    Ambiguous(Vec<String>),
}

fn find_country_row(table: &Table, subject: &str) -> Lookup {
    let direct = RowKey::from(subject);
    if let Some(at) = table.position(&direct) {
        return Lookup::Row(at);
    }
    let tag = tag_of_subject(subject);
    let matches: Vec<usize> = table
        .rows()
        .iter()
        .enumerate()
        .filter(|(_, row)| row.key.as_str() == tag || row.key.as_str().split_once('#').is_some_and(|(t, _)| t == tag))
        .map(|(i, _)| i)
        .collect();
    match matches.as_slice() {
        [one] => Lookup::Row(*one),
        [] => Lookup::Absent,
        many => Lookup::Ambiguous(many.iter().map(|&i| table.rows()[i].key.as_str().to_owned()).collect()),
    }
}

fn identity_from(table: &Table, row: usize, fallback_tag: &str) -> (String, TextValue, Option<Paint>, Option<Art>) {
    let tag = table
        .column(TAG.key)
        .and_then(|c| table.cell(row, c).text())
        .and_then(TextValue::text)
        .map(|t| t.as_str().to_owned())
        .unwrap_or_else(|| fallback_tag.to_owned());
    let name = table
        .column(NAME.key)
        .and_then(|c| table.cell(row, c).text().cloned())
        .unwrap_or_else(|| Text::new(tag.as_str()).map_or_else(|_| TextValue::NotRecorded(reason(COUNTRY_NOT_RECORDED)), TextValue::Known));
    let paint = table.column(PAINT.key).and_then(|c| table.cell(row, c).paint());
    let art = table.column(ART.key).and_then(|c| table.cell(row, c).art().cloned());
    (tag, name, paint, art)
}

fn missing_measures() -> [ArmyMeasureReading; 6] {
    ArmyMeasure::ALL.map(|measure| ArmyMeasureReading { measure, value: Value::NotRecorded(reason(MEASURE_NOT_RECORDED)) })
}

fn value_of(table: &Table, row: usize, col: &str) -> Value {
    table
        .column(col)
        .and_then(|c| table.cell(row, c).value().cloned())
        .unwrap_or_else(|| Value::NotRecorded(reason(MEASURE_NOT_RECORDED)))
}

fn share_permille(part: &Value, total: Option<Fixed>) -> Option<u32> {
    let total = total.filter(|t| t.units() > 0)?;
    let v = part.measured().filter(|m| !m.is_negative())?;
    let ratio = v.to_f64() / total.to_f64();
    if !ratio.is_finite() {
        return None;
    }
    Some((ratio * 1000.0).round().clamp(0.0, 1000.0) as u32)
}

pub fn build_army_size_detail(
    subject: &str,
    hour: i32,
    measure: ArmyMeasure,
    scope: ArmyScope,
    army: Result<&State, &str>,
    countries: Option<Result<&State, &str>>,
) -> ArmySizeDetail {
    let fallback_tag = tag_of_subject(subject).to_owned();
    let mut country_name = Text::new(fallback_tag.as_str()).map_or_else(|_| TextValue::NotRecorded(reason(COUNTRY_NOT_RECORDED)), TextValue::Known);
    let mut country_paint = None;
    let mut country_art = None;
    let mut resolved_tag = fallback_tag.clone();

    let mut exists_in_countries: Option<bool> = None;
    if let Some(Ok(c_state)) = countries
        && c_state.missing.is_none()
    {
        match find_country_row(&c_state.table, subject) {
            Lookup::Row(idx) => {
                exists_in_countries = Some(true);
                let (tag, name, paint, art) = identity_from(&c_state.table, idx, &fallback_tag);
                resolved_tag = tag;
                country_name = name;
                country_paint = paint;
                country_art = art;
            }
            Lookup::Absent => {
                exists_in_countries = Some(false);
            }
            Lookup::Ambiguous(_) => {
                exists_in_countries = Some(true);
            }
        }
    }

    let state = match army {
        Ok(state) => state,
        Err(why) => {
            return ArmySizeDetail {
                subject: subject.to_owned(),
                tag: resolved_tag,
                hour,
                measure,
                scope,
                country_name,
                country_paint,
                country_art,
                state: ArmyForceState::Refused(why.to_owned()),
                measures: missing_measures(),
                parts_missing: None,
                parts: Vec::new(),
            };
        }
    };

    if let Some(why) = &state.missing {
        return ArmySizeDetail {
            subject: subject.to_owned(),
            tag: resolved_tag,
            hour,
            measure,
            scope,
            country_name,
            country_paint,
            country_art,
            state: ArmyForceState::Refused(why.to_string()),
            measures: missing_measures(),
            parts_missing: None,
            parts: Vec::new(),
        };
    }

    let row = match find_country_row(&state.table, subject) {
        Lookup::Row(idx) => idx,
        Lookup::Ambiguous(keys) => {
            let why = format!("{fallback_tag} is held by {} countries at this hour ({}); choose one of them.", keys.len(), keys.join(", "));
            return ArmySizeDetail {
                subject: subject.to_owned(),
                tag: resolved_tag,
                hour,
                measure,
                scope,
                country_name,
                country_paint,
                country_art,
                state: ArmyForceState::AmbiguousHolder(why),
                measures: missing_measures(),
                parts_missing: None,
                parts: Vec::new(),
            };
        }
        Lookup::Absent => {
            let force_state = if exists_in_countries == Some(false) {
                ArmyForceState::AbsentCountry
            } else {
                ArmyForceState::NoTotalsForCountry
            };
            return ArmySizeDetail {
                subject: subject.to_owned(),
                tag: resolved_tag,
                hour,
                measure,
                scope,
                country_name,
                country_paint,
                country_art,
                state: force_state,
                measures: missing_measures(),
                parts_missing: None,
                parts: Vec::new(),
            };
        }
    };

    let (tag, name, paint, art) = identity_from(&state.table, row, &resolved_tag);
    let measures = ArmyMeasure::ALL.map(|m| ArmyMeasureReading { measure: m, value: value_of(&state.table, row, m.as_str()) });
    let chosen_total = measures.iter().find(|reading| reading.measure == measure).and_then(|reading| reading.value.measured());

    let composition_missing = state.table.column(COMPOSITION.key).and_then(|c| match state.table.cell(row, c) {
        Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why)) => Some(why.as_str().to_owned()),
        Cell::Text(TextValue::Partial { reason: why, .. }) => Some(why.as_str().to_owned()),
        _ => None,
    });
    let parts_missing = composition_missing.or_else(|| state.population.breakdown.as_ref().map(|r| r.as_str().to_owned()));

    let mut parts: Vec<(usize, ArmyPartRow)> = Vec::new();
    if parts_missing.is_none() {
        for (ord, (col_idx, col)) in state.table.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with(PART) && c.key.len() > PART.len()).enumerate() {
            let value = state
                .table
                .cell(row, col_idx)
                .value()
                .cloned()
                .unwrap_or_else(|| Value::NotRecorded(reason(MEASURE_NOT_RECORDED)));
            let keep = match value.measured() {
                Some(v) => v.units() != 0,
                None => !matches!(value, Value::NotApplicable(_)),
            };
            if !keep {
                continue;
            }
            let raw_key = col.key.strip_prefix(PART).unwrap_or(&col.key);
            let unresolved = raw_key.starts_with("unknown:").then(|| UNRESOLVED_PART.to_owned());
            let label = if unresolved.is_some() {
                let tail = raw_key.trim_start_matches("unknown:");
                if tail.is_empty() { col.label.to_string() } else { format!("{} ({tail})", col.label) }
            } else {
                col.label.to_string()
            };
            parts.push((
                ord,
                ArmyPartRow {
                    key: raw_key.to_owned(),
                    label,
                    paint: col.paint,
                    share_permille: share_permille(&value, chosen_total),
                    value,
                    unresolved,
                },
            ));
        }
    }

    parts.sort_by(|(ord_a, a), (ord_b, b)| match (a.value.measured(), b.value.measured()) {
        (Some(va), Some(vb)) => vb.cmp(&va).then_with(|| ord_a.cmp(ord_b)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => ord_a.cmp(ord_b),
    });
    let parts: Vec<ArmyPartRow> = parts.into_iter().map(|(_, part)| part).collect();

    let force_state = if parts_missing.is_none() && parts.is_empty() && chosen_total == Some(Fixed::ZERO) {
        ArmyForceState::EmptyForce
    } else {
        ArmyForceState::Recorded
    };

    ArmySizeDetail {
        subject: subject.to_owned(),
        tag,
        hour,
        measure,
        scope,
        country_name: name,
        country_paint: paint.or(country_paint),
        country_art: art.or(country_art),
        state: force_state,
        measures,
        parts_missing,
        parts,
    }
}
