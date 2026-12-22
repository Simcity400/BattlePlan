use std::collections::BTreeMap;


pub const PURPOSE_NEW: u8 = 1;
pub const PURPOSE_CONVERTED: u8 = 2;
pub const PURPOSE_REFIT: u8 = 3;

pub(crate) const REASON_NOT_RECORDED: u8 = 1;
pub(crate) const REASON_LOST_OUTPUT: u8 = 3;
pub(crate) const REASON_MISSED_PUBLICATION: u8 = 4;
pub(crate) const REASON_ROCKET_INPUT_INEXACT: u8 = 5;
pub(crate) const REASON_ROCKET_OWNER_UNREADABLE: u8 = 6;

pub mod modifier_keys {
    pub const LINE_CHANGE_PRODUCTION_EFFICIENCY_FACTOR: u32 = 0xa5;
    pub const OUT_OF_POWER_IMPACT_FACTOR: u32 = 0xa8;
    pub const PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR: u32 = 0xa9;
    pub const PRODUCTION_FACTORY_EFFICIENCY_GAIN_FACTOR: u32 = 0xaa;
    pub const PRODUCTION_FACTORY_START_EFFICIENCY_FACTOR: u32 = 0xab;
    pub const INDUSTRIAL_CAPACITY_FACTORY: u32 = 0xd4;
    pub const INDUSTRIAL_CAPACITY_FACTORY_POWERED: u32 = 0xd5;
    pub const INDUSTRIAL_CAPACITY_DOCKYARD: u32 = 0xd6;
    pub const INDUSTRIAL_CAPACITY_DOCKYARD_POWERED: u32 = 0xd7;
    pub const EQUIPMENT_CONVERSION_SPEED: u32 = 0xdc;
    pub const REFIT_SPEED: u32 = 0x1d5;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProducedCount {
    Units,
    #[default]
    Ic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProducedUnknown {
    NotRecorded,
    UnitsInexact,
    SpendingUnavailable,
    LostOutput,
    MissedPublication,
    TypeNotRecorded,
    WindowIncomplete,
    ObservationRestarted,
    RocketTableUnavailable,
    RocketInputInexact,
    RocketOwnerUnreadable,
    OutOfRange,
    MissedAtLoad,
}

impl ProducedUnknown {
    pub fn from_total_reason(code: u8) -> Self {
        match code {
            REASON_NOT_RECORDED => Self::NotRecorded,
            REASON_LOST_OUTPUT => Self::LostOutput,
            REASON_MISSED_PUBLICATION => Self::MissedPublication,
            REASON_ROCKET_INPUT_INEXACT => Self::RocketInputInexact,
            REASON_ROCKET_OWNER_UNREADABLE => Self::RocketOwnerUnreadable,
            _ => Self::SpendingUnavailable,
        }
    }

    pub fn reason_text(self) -> &'static str {
        match self {
            Self::NotRecorded => "Production was not recorded for this country then.",
            Self::UnitsInexact => "A production line left a delivery out of its count.",
            Self::SpendingUnavailable => "The factory IC a line applied was not recorded.",
            Self::LostOutput => "A production line went without its final count.",
            Self::MissedPublication => "Production was not read at some hours.",
            Self::TypeNotRecorded => "Designs whose type was not recorded hold output that could be of this type.",
            Self::WindowIncomplete => "The window reaches before this country's recorded production.",
            Self::ObservationRestarted => "Production counting began again inside the window.",
            Self::RocketTableUnavailable => "Rocket site output was not recorded then.",
            Self::RocketInputInexact => "Rocket site output was not counted exactly.",
            Self::RocketOwnerUnreadable => "Rocket site output of an unknown country was recorded.",
            Self::OutOfRange => "The amount is too large to show exactly.",
            Self::MissedAtLoad => "Production in hours the recording missed at a load is not counted, so this is at least the amount.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Amount {
    Known(i128),
    Unknown(ProducedUnknown),
}

impl Amount {
    pub fn plus(self, other: Self) -> Self {
        match (self, other) {
            (Self::Known(a), Self::Known(b)) => a.checked_add(b).map_or(Self::Unknown(ProducedUnknown::OutOfRange), Self::Known),
            (Self::Unknown(reason), _) | (_, Self::Unknown(reason)) => Self::Unknown(reason),
        }
    }

    pub fn minus(self, other: Self) -> Self {
        match (self, other) {
            (Self::Known(a), Self::Known(b)) => a.checked_sub(b).map_or(Self::Unknown(ProducedUnknown::OutOfRange), Self::Known),
            (Self::Unknown(reason), _) | (_, Self::Unknown(reason)) => Self::Unknown(reason),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProducedChoice {
    pub count: ProducedCount,
    pub refits: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DesignRow {
    pub purpose: u8,
    pub units: i64,
    pub inexact_rows: i64,
    pub spent: Option<i64>,
    pub spent_reason: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RocketRow {
    pub units: i64,
    pub units_exact: bool,
    pub spent: i64,
}

impl RocketRow {
    pub fn amount(&self, count: ProducedCount) -> Amount {
        match count {
            ProducedCount::Units if !self.units_exact => Amount::Unknown(ProducedUnknown::RocketInputInexact),
            ProducedCount::Units => Amount::Known(i128::from(self.units)),
            ProducedCount::Ic => Amount::Known(i128::from(self.spent)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProductionCoverage {
    pub observation: Option<i32>,
    pub units_unknown_from: Option<i32>,
    pub spending_unknown_from: Option<i32>,
    pub reason: u8,
}

impl ProductionCoverage {
    pub fn unknown(&self, count: ProducedCount, hour: i32) -> Option<ProducedUnknown> {
        let from = match count {
            ProducedCount::Units => self.units_unknown_from,
            ProducedCount::Ic => self.spending_unknown_from,
        }?;
        (from <= hour).then(|| ProducedUnknown::from_total_reason(self.reason))
    }
}

pub type ObservationPair = (Option<i32>, Option<i32>);
pub type Counted = (Amount, ObservationPair);

pub fn encode_design_rows(rows: &[DesignRow]) -> String {
    let mut out = String::new();
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        let spent = row.spent.map_or_else(String::new, |v| v.to_string());
        out.push_str(&format!("{}:{}:{}:{}:{}", row.purpose, row.units, row.inexact_rows, spent, row.spent_reason));
    }
    out
}

pub fn decode_design_rows(text: &str) -> Result<Vec<DesignRow>, String> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in text.split(';') {
        let parts: Vec<&str> = entry.split(':').collect();
        if parts.len() != 5 {
            return Err("Malformed produced design row payload".to_owned());
        }
        let purpose = parts[0].parse::<u8>().map_err(|_| "Malformed design row purpose".to_owned())?;
        let units = parts[1].parse::<i64>().map_err(|_| "Malformed design row units".to_owned())?;
        let inexact_rows = parts[2].parse::<i64>().map_err(|_| "Malformed design row inexact count".to_owned())?;
        let spent = if parts[3].is_empty() {
            None
        } else {
            Some(parts[3].parse::<i64>().map_err(|_| "Malformed design row spent".to_owned())?)
        };
        let spent_reason = parts[4].parse::<u8>().map_err(|_| "Malformed design row spent reason".to_owned())?;
        out.push(DesignRow { purpose, units, inexact_rows, spent, spent_reason });
    }
    Ok(out)
}

pub fn encode_rocket_row(row: RocketRow) -> String {
    format!("{}:{}:{}", row.units, u8::from(row.units_exact), row.spent)
}

pub fn decode_rocket_row(text: &str) -> Result<RocketRow, String> {
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() != 3 {
        return Err("Malformed rocket output payload".to_owned());
    }
    let units = parts[0].parse::<i64>().map_err(|_| "Malformed rocket units".to_owned())?;
    let units_exact = parts[1].parse::<u8>().map_err(|_| "Malformed rocket exact flag".to_owned())? != 0;
    let spent = parts[2].parse::<i64>().map_err(|_| "Malformed rocket spent".to_owned())?;
    Ok(RocketRow { units, units_exact, spent })
}
