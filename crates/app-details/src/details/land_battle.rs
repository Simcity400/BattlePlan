use std::sync::Arc;

use game_model::battle_link::HourSpan;
use game_model::land_battle::{BattleResult, LandBattleCourse};
use scene_marks::Rect;
use crate::missing::DASH;

pub const DETAILS_TAB: &str = "Details";
pub const COURSE_UNREAD: &str = "The battle’s course couldn’t be read.";
pub const TRY_AGAIN: &str = "Try Again";
pub const ATTACKER_ROLE: &str = "Attacker";
pub const DEFENDER_ROLE: &str = "Defender";
pub const RESULT_LABEL: &str = "Result";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CourseState {
    Wanted,
    Loading,
    Ready(Arc<LandBattleCourse>),
    Missing(String),
    Failed(String),
}

impl CourseState {
    pub fn course(&self) -> Option<&LandBattleCourse> {
        match self {
            Self::Ready(course) => Some(course),
            _ => None,
        }
    }

    pub fn hash_into(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        std::mem::discriminant(self).hash(hasher);
        match self {
            Self::Wanted | Self::Loading => {}
            Self::Ready(course) => {
                course.key.hash(hasher);
                course.runs.len().hash(hasher);
                course.reads.len().hash(hasher);
                course.end_hour.hash(hasher);
                course.result.hash(hasher);
                course.terrain.hash(hasher);
                course.place.hash(hasher);
            }
            Self::Missing(why) | Self::Failed(why) => why.hash(hasher),
        }
    }
}

pub struct DetailsLaid {
    pub content_height: f32,
    pub retry_rect: Option<Rect>,
    pub nodes: Vec<crate::access::Node>,
}

pub fn header_title(course: Option<&LandBattleCourse>, fallback: &str) -> String {
    match course.and_then(|c| c.place.as_deref()) {
        Some(place) if !place.is_empty() => place.to_owned(),
        _ => fallback.to_owned(),
    }
}

pub fn header_span(course: Option<&LandBattleCourse>, as_of: i32, clock_span: Option<HourSpan>) -> Option<String> {
    let Some(course) = course else {
        return clock_span.map(|span| widget_data::date::format_date_range(span.first, span.last));
    };
    let end = course.gated_end_hour(as_of);
    let base = if course.result == BattleResult::Ongoing {
        widget_data::date::format_date_range(course.start_hour, as_of)
    } else if let Some(end_hour) = end {
        widget_data::date::format_date_range(course.start_hour, end_hour)
    } else if course.end_seen {
        format!("{} – {DASH}", widget_data::date::format_day(course.start_hour))
    } else {
        widget_data::date::format_day(course.start_hour)
    };
    Some(base)
}

