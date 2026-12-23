use std::sync::Arc;

use app_state::details::Read;
use game_model::battle_link::{HourSpan, NavalBattleKey};
use game_model::naval_battle::{NavalBattleDetail, NavalBattleStatus, SinkingSummary};
use scene_marks::Rect;
use crate::missing::{BUSY, BLANK_VALUE};
use widget_data::tooltip::{Listed, TipRow, TipValue, Tone};

pub const DETAIL_UNREAD: &str = "The naval battle’s details couldn’t be read.";
pub const READING_SINKING: &str = BUSY;
pub const BATTLE_NOT_AVAILABLE: &str = "Battle not available";
pub const TRY_AGAIN: &str = "Try Again";
pub const ATTACKING_FLEETS: &str = "Attacking Fleets";
pub const DEFENDING_FLEETS: &str = "Defending Fleets";
pub const NAMED_SHIPS_LOST: &str = "Named Ships Lost";
pub const SINKING_HEADING: &str = "Sinking";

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

    pub(crate) fn hash_into(&self, hasher: &mut impl std::hash::Hasher) {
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

    pub(crate) fn hash_into(&self, hasher: &mut impl std::hash::Hasher) {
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
    let status = |label: &str| TipRow {
        divider: true,
        tone: Tone::Muted,
        ..TipRow::new(label, TipValue::Text(String::new()))
    };
    match read {
        Read::Loading => vec![status(BUSY)],
        Read::Failed(_) => vec![status("Couldn’t load battle details.")],
        Read::Missing(_) | Read::Unsupported(_) | Read::Empty => Vec::new(),
        Read::Ready(detail) => {
            let mut rows = Vec::new();
            let (_, fleets) = detail.fleets_at(as_of, true, as_of);
            for (heading, mut side) in [ATTACKING_FLEETS, DEFENDING_FLEETS].into_iter().zip(fleets) {
                if side.names.is_empty() {
                    continue;
                }
                if side.unknown.is_some() {
                    side.names.push(BLANK_VALUE.to_owned());
                }
                rows.push(TipRow::new(heading, TipValue::List(Listed::of(side.names))));
            }
            let (ship_read, ships) = detail.named_ships_at(as_of, true, as_of);
            if detail.unavailable.is_none() && ship_read.is_some() && !ships.is_empty() {
                let names = ships.iter().map(|ship| ship.name.as_ref().or(ship.class_name.as_ref()).map_or(BLANK_VALUE, String::as_str).to_owned());
                let mut lost = TipRow::new(NAMED_SHIPS_LOST, TipValue::List(Listed::of(names)));
                if let [ship] = ships.as_slice() {
                    lost = lost.at(ship.sink_hour);
                    if let (Some(name), Some(class)) = (&ship.name, &ship.class_name) {
                        lost.value = TipValue::Text(format!("{name} ({class})"));
                    }
                }
                rows.push(lost);
            }
            if let Some(first) = rows.first_mut() {
                first.divider = true;
            }
            rows
        }
    }
}
