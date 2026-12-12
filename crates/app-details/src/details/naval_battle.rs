use std::sync::Arc;

use app_state::details::Read;
use game_model::battle_link::{HourSpan, NavalBattleKey};
use game_model::naval_battle::{NO_FLEETS, NO_NAMED_SHIPS, NavalBattleDetail, NavalBattleStatus, SinkingSummary};
use scene_marks::Rect;
use crate::missing::{BUSY, DASH, NOT_RECORDED};
use widget_data::tooltip::{TipRow, TipValue, Tone};

pub const DETAIL_UNREAD: &str = "The naval battle’s details couldn’t be read.";
pub const READING_SINKING: &str = BUSY;
pub const BATTLE_NOT_AVAILABLE: &str = "Battle not available";
pub const TRY_AGAIN: &str = "Try Again";
pub const ATTACKER_ROLE: &str = "Attacker";
pub const DEFENDER_ROLE: &str = "Defender";
pub const ATTACKING_FLEETS: &str = "Attacking Fleets";
pub const DEFENDING_FLEETS: &str = "Defending Fleets";
pub const NAMED_SHIPS_LOST: &str = "Named Ships Lost";
pub const SINKING_HEADING: &str = "Sinking";
pub const RESULT_LABEL: &str = "Result";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetailState {
    Wanted,
    Loading,
    Ready(Arc<NavalBattleDetail>),
    Missing(String),
    Failed(String),
}

impl DetailState {
    pub fn detail(&self) -> Option<&NavalBattleDetail> {
        match self {
            Self::Ready(detail) => Some(detail),
            _ => None,
        }
    }

    pub fn hash_into(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        std::mem::discriminant(self).hash(hasher);
        match self {
            Self::Wanted | Self::Loading => {}
            Self::Ready(detail) => {
                detail.key.hash(hasher);
                detail.reads.len().hash(hasher);
                detail.fleet_reads.len().hash(hasher);
                detail.named_ships.len().hash(hasher);
                detail.status.hash(hasher);
                detail.end_hour.hash(hasher);
                detail.place.hash(hasher);
                detail.ship_read.hash(hasher);
            }
            Self::Missing(why) | Self::Failed(why) => why.hash(hasher),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SinkingState {
    None,
    Loading,
    Unlinked {
        summary: Option<Arc<SinkingSummary>>,
        reason: String,
        retryable: bool,
    },
    Linked {
        summary: Arc<SinkingSummary>,
        key: NavalBattleKey,
    },
}

impl SinkingState {
    pub fn summary(&self) -> Option<&SinkingSummary> {
        match self {
            Self::Linked { summary, .. } => Some(summary),
            Self::Unlinked { summary, .. } => summary.as_deref(),
            Self::None | Self::Loading => None,
        }
    }

    pub fn is_unlinked(&self) -> bool {
        matches!(self, Self::Unlinked { .. })
    }

    pub fn hash_into(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        std::mem::discriminant(self).hash(hasher);
        match self {
            Self::None | Self::Loading => {}
            Self::Unlinked { summary, reason, retryable } => {
                reason.hash(hasher);
                retryable.hash(hasher);
                if let Some(s) = summary {
                    s.sink_hour.hash(hasher);
                    s.ship.hash(hasher);
                    s.sea_zone.hash(hasher);
                }
            }
            Self::Linked { summary, key } => {
                key.hash(hasher);
                summary.sink_hour.hash(hasher);
                summary.ship.hash(hasher);
            }
        }
    }
}

pub struct DetailsLaid {
    pub content_height: f32,
    pub retry_rect: Option<Rect>,
    pub nodes: Vec<crate::access::Node>,
}

pub fn header_title(detail: Option<&NavalBattleDetail>, sinking: &SinkingState, fallback: &str) -> String {
    let place = detail.and_then(|d| d.place.as_deref()).filter(|s| !s.is_empty());
    let ship = sinking.summary().and_then(|s| s.ship.as_deref()).filter(|s| !s.is_empty());
    match (ship, place) {
        (Some(ship), Some(place)) => format!("{ship} · {place}"),
        (Some(ship), None) => ship.to_owned(),
        (None, Some(place)) => place.to_owned(),
        (None, None) => fallback.to_owned(),
    }
}

pub fn header_span(
    detail: Option<&NavalBattleDetail>,
    sinking: &SinkingState,
    as_of: i32,
    clock_span: Option<HourSpan>,
) -> Option<String> {
    if let Some(detail) = detail {
        let end = detail.gated_end_hour(as_of);
        if detail.status == NavalBattleStatus::Ongoing {
            return Some(widget_data::date::format_date_range(detail.start_hour, as_of));
        }
        if let Some(end_hour) = end {
            return Some(widget_data::date::format_date_range(detail.start_hour, end_hour));
        }
        return Some(widget_data::date::format_day(detail.start_hour));
    }
    if let Some(summary) = sinking.summary() {
        return Some(widget_data::date::format_date_time(summary.sink_hour));
    }
    clock_span.map(|span| widget_data::date::format_date_range(span.first, span.last))
}

pub fn hover_tooltip_rows(read: &Read<NavalBattleDetail>, as_of: i32) -> Vec<TipRow> {
    let divider_row = |label: &str, value: TipValue, strong: bool, tone: Tone| TipRow {
        divider: true,
        strong,
        tone,
        ..TipRow::new(label, value)
    };
    let indent_row = |label: String, value: TipValue, tone: Tone| TipRow {
        indent: true,
        tone,
        ..TipRow::new(label, value)
    };
    match read {
        Read::Loading => vec![divider_row(BUSY, TipValue::Text(String::new()), false, Tone::Muted)],
        Read::Failed(_) => vec![divider_row("Couldn’t load battle details.", TipValue::Text(String::new()), false, Tone::Muted)],
        Read::Missing(_) | Read::Unsupported(_) | Read::Empty => vec![divider_row(NOT_RECORDED, TipValue::Text(String::new()), false, Tone::Muted)],
        Read::Ready(detail) => {
            let mut rows = Vec::new();
            let (_, fleets) = detail.fleets_at(as_of, true, as_of);
            for (index, side) in fleets.iter().enumerate() {
                let heading = if index == 0 { ATTACKING_FLEETS } else { DEFENDING_FLEETS };
                rows.push(divider_row(heading, TipValue::Text(String::new()), true, Tone::Default));
                for name in &side.names {
                    rows.push(indent_row(name.clone(), TipValue::Text(String::new()), Tone::Default));
                }
                if side.unknown.is_some() {
                    rows.push(indent_row(DASH.to_owned(), TipValue::Text(String::new()), Tone::Muted));
                }
                if side.names.is_empty() && side.unknown.is_none() {
                    rows.push(indent_row(NO_FLEETS.to_owned(), TipValue::Text(String::new()), Tone::Default));
                }
            }
            rows.push(divider_row(NAMED_SHIPS_LOST, TipValue::Text(String::new()), true, Tone::Default));
            let (ship_read, ships) = detail.named_ships_at(as_of, true, as_of);
            if detail.unavailable.is_some() || ship_read.is_none() {
                rows.push(TipRow::new(DASH, TipValue::Text(String::new())).tone(Tone::Muted));
            } else if ships.is_empty() {
                rows.push(TipRow::new(NO_NAMED_SHIPS, TipValue::Text(String::new())).tone(Tone::Muted));
            } else {
                for ship in ships {
                    let name = ship.name.as_deref().unwrap_or(DASH);
                    let class = ship.class_name.as_deref().unwrap_or(DASH);
                    rows.push(indent_row(name.to_owned(), TipValue::Text(class.to_owned()), Tone::Default));
                    rows.push(indent_row("Sunk".to_owned(), TipValue::Text(widget_data::date::format_date_time(ship.sink_hour)), Tone::Default));
                }
            }
            rows
        }
    }
}
