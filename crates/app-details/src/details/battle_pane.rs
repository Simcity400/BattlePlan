use game_model::land_battle::{ChartRun, FIXED5_DECIMALS};
use native_world::battle_weather;
use widget_data::{Fixed, Format};

use crate::missing::BLANK_VALUE;

pub const ATTACKER: &str = "Attacker";
pub const DEFENDER: &str = "Defender";
pub const WON: &str = "Won";
pub const CASUALTIES: &str = "Casualties";
pub const PER_DAY: &str = "Per Day";
pub const IC_LOST: &str = "IC Lost";
pub const MEN: &str = "Men";
pub const DIVISIONS: &str = "Divisions";
pub const DIVISIONS_JOINED: &str = "Divisions Joined";
pub const PROGRESS: &str = "Progress";
pub const SHIPS_SUNK: &str = "Ships Sunk";
pub const SHIPS_ENGAGED: &str = "Ships Engaged";
pub const SHIPS_DAMAGED: &str = "Ships Damaged";
pub const CONVOYS: &str = "Convoys";
pub const CONVOY: &str = "Convoy";
pub const EQUIPMENT_LOST: &str = "Equipment Lost";
pub const ORGANISATION: &str = "Organisation";
pub const STRENGTH: &str = "Strength";
pub const ORGANISATION_NOW: &str = "Organisation Now";
pub const STRENGTH_NOW: &str = "Strength Now";
pub const LOWEST_ORGANISATION: &str = "Lowest Organisation";
pub const REINFORCEMENTS: &str = "Reinforcements";
pub const DIVISIONS_COMMITTED: &str = "Divisions Committed";
pub const MOST_IN_RESERVE: &str = "Most In Reserve";
pub const ARRIVALS: &str = "Arrivals";
pub const TACTICS: &str = "Tactics";
pub const WEATHER: &str = "Weather";
pub const DAY: &str = "Day";
pub const DAYS: &str = "Days";
pub const DAMAGE_BY_SOURCE: &str = "Damage By Source";
pub const DAMAGE_TO: &str = "Damage To";
pub const HIT_POINTS: &str = "Hit Points";
pub const DAMAGE_TAKEN: &str = "Damage Taken";
pub const DAMAGED_BY: &str = "Damaged By";
pub const SUNK_BY: &str = "Sunk By";
pub const SUNK: &str = "Sunk";
pub const ENTERED_WITH: &str = "Entered With";
pub const MORE: &str = "More";
pub const FEWER: &str = "Fewer";
pub const UNITS_LOST: &str = "Units Lost";
pub const SHARE_OF_IC: &str = "Share Of IC Lost";
pub const COURSE_UNREAD: &str = super::land_battle::COURSE_UNREAD;
pub const TRY_AGAIN: &str = super::land_battle::TRY_AGAIN;

pub const ITEMS_PER_SIDE: usize = 1 << 14;

pub const LIST_ROWS: usize = 4;
pub const EQUIPMENT_ROWS: usize = 3;
pub const TACTIC_ROWS: usize = 4;
pub const SOURCE_SHIPS: usize = 3;
pub const STAT_SPRITE: &str = "GFX_navalcombat_stats";
pub const STAT_FRAMES: [u32; 4] = [2, 3, 4, 6];
pub const BOMBER_SPRITE: &str = "GFX_navalcombat_air_icon_small_plane_naval_bomber_airframe";
pub const HULL_SPRITE: &str = "GFX_navalcombat_ship_icon_";
pub const LANE_SERIES: [u8; 5] = [0, 3, 4, 5, 1];

pub type Sides<T> = [T; 2];
pub type Spot = [f32; 2];
pub const PAIR: usize = 2;
pub const PERCENT: f64 = 100.0;
pub const COURSE_CASUALTIES: u8 = 0;
pub const COURSE_PER_DAY: u8 = 1;
pub const COURSE_MEN: u8 = 2;
pub const COURSE_DIVISIONS: u8 = 3;
pub const COURSE_PROGRESS: u8 = 4;
pub const BOMBER_LANE: usize = 4;
const FIXED5: i64 = 100_000;
const PER_MILLE: f64 = 1_000.0;

pub fn share_percent(share: f32) -> String {
    widget_data::format::percent_text((f64::from(share) * PERCENT).round() as i64)
}

pub fn split_percents(share: f64) -> Sides<String> {
    let first = (share * PERCENT).round() as i64;
    [widget_data::format::percent_text(first), widget_data::format::percent_text(PERCENT as i64 - first)]
}

pub fn fixed5_value(raw: i64) -> f64 {
    raw as f64 / FIXED5 as f64
}

pub fn fixed5_rounded(raw: i64) -> i64 {
    (raw + raw.signum() * (FIXED5 / PAIR as i64)) / FIXED5
}

pub fn per_mille(value: i64) -> f64 {
    value as f64 / PER_MILLE
}

pub fn per_mille_share(value: u16) -> f32 {
    (f64::from(value) / PER_MILLE) as f32
}

pub fn days_since(hour: i32, start: i32) -> f64 {
    f64::from((hour - start).max(0)) / f64::from(super::battle::DAY)
}

pub fn hour_edges(first: i32, last: i32) -> (f64, f64) {
    let edge = f64::midpoint(1.0, 0.0);
    (f64::from(first) - edge, f64::from(last) + edge)
}

pub fn lane_frame(lane: usize) -> Option<u32> {
    STAT_FRAMES.get(lane).copied()
}

pub fn daily_losses(course: &game_model::land_battle::LandBattleCourse, side: usize, upto: i32) -> Vec<(i32, Option<f64>)> {
    let day = super::battle::DAY;
    let mut out = Vec::new();
    let mut prev = 0_i64;
    let mut day_start = course.start_hour;
    let mut sum = 0_i64;
    for read in course.reads.iter().filter(|read| read.hour <= upto) {
        let Ok(value) = read.manpower[side] else { continue };
        while read.hour >= day_start + day {
            out.push((day_start, Some(sum as f64)));
            out.push((day_start + day - 1, Some(sum as f64)));
            day_start += day;
            sum = 0;
        }
        sum += (value - prev).max(0);
        prev = value;
    }
    out.push((day_start, Some(sum as f64)));
    out.push((upto.max(day_start), Some(sum as f64)));
    out
}

pub fn whole(value: i64) -> String {
    widget_data::format::format_shown(Fixed::integer(i128::from(value)), &Format::Integer).unwrap_or_else(|_| value.to_string())
}

pub fn fixed5(raw: i64) -> String {
    match Fixed::from_i64(raw, FIXED5_DECIMALS) {
        Ok(fixed) => widget_data::format::format_shown(fixed, &Format::Integer).unwrap_or_else(|_| whole(raw / 100_000)),
        Err(_) => whole(raw / 100_000),
    }
}

pub fn tenths(raw: i64) -> String {
    let tenths = (raw + raw.signum() * 5_000) / 10_000;
    format!("{}.{}", whole(tenths / 10), (tenths % 10).abs())
}

pub fn compact(value: f64) -> String {
    let n = value.round() as i64;
    widget_data::format::format_compact(Fixed::integer(i128::from(n)), &Format::Integer).map_or_else(|_| whole(n), |compact| compact.text)
}

pub fn percent(share: i64) -> String {
    widget_data::format::percent_text((share + 500) / 1_000)
}

pub fn value_labels(min: f64, max: f64, percent: bool, only: Option<f64>) -> Vec<(f32, String)> {
    let format = if percent { Format::Number(widget_data::NumberFormat::new(0).percent(widget_data::format::Percent::Points)) } else { Format::Integer };
    let span = max - min;
    let frac = |v: f64| if span > 0.0 { ((v - min) / span).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let values: Vec<f64> = only.map_or_else(|| vec![min, min + span / 2.0, max], |v| vec![v]);
    let ticks: Vec<scene_marks::motion::Decimal> = values.iter().filter_map(|v| Fixed::from_f64(*v).ok()).map(|f| scene_marks::motion::Decimal { units: f.units(), scale: f.scale() }).collect();
    values.iter().zip(widget_core::paint::tick_labels(&ticks, &format)).filter(|(_, label)| !label.is_empty()).map(|(v, label)| (frac(*v), label)).collect()
}

pub fn day_labels(start: i32, end: i32) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    for (slot, hour) in [start, i32::midpoint(start, end), end].into_iter().enumerate() {
        let label = day(hour);
        if !out.iter().any(|(_, held)| *held == label) {
            out.push((slot, label));
        }
    }
    out
}

pub fn day(hour: i32) -> String {
    widget_data::date::format_day(hour)
}

pub fn hour_of(hour: i32) -> String {
    widget_data::date::format_date_time(hour)
}

pub fn steps(runs: &[ChartRun]) -> Vec<(i32, Option<f64>)> {
    let mut out = Vec::new();
    for run in runs {
        if run.break_before {
            out.push((run.first_hour, None));
        }
        out.push((run.first_hour, Some(run.value as f64)));
        out.push((run.last_hour, Some(run.value as f64)));
    }
    out
}

pub fn nice(max: f64) -> f64 {
    if max <= 0.0 {
        return 1.0;
    }
    let power = 10f64.powf(max.log10().floor());
    for step in [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0] {
        if step * power >= max {
            return step * power;
        }
    }
    10.0 * power
}

pub fn short_day(hour: i32) -> String {
    match widget_data::date::clock(hour) {
        Some(date) => format!("{} {}", date.day, widget_data::date::short_month(date.month)),
        None => BLANK_VALUE.to_owned(),
    }
}

pub fn short_hour(hour: i32) -> String {
    match widget_data::date::clock(hour) {
        Some(date) => format!("{} · {}", short_day(hour), widget_data::date::format_time(date.hour)),
        None => BLANK_VALUE.to_owned(),
    }
}

pub fn day_label(day: i32) -> String {
    widget_data::date::format_day(battle_weather::first_hour_of(day))
}

pub fn title_words(raw: &str) -> String {
    let named = raw.split([':', '$']).next().unwrap_or(raw);
    let trimmed = named.trim();
    let bare = trimmed.strip_prefix("By ").or_else(|| trimmed.strip_prefix("by ")).unwrap_or(trimmed);
    bare.split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map(|first| first.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::{day_labels, title_words, value_labels};

    #[test]
    fn a_chart_axis_never_repeats_a_label_and_one_value_gets_one_label() {
        let said = |labels: Vec<(f32, String)>| labels.into_iter().map(|(_, l)| l).collect::<Vec<_>>();
        assert_eq!(said(value_labels(0.0, 1.0, false, None)), ["0", "0.5", "1"], "the middle of a 0 to 1 axis reads 0.5, never a second 1");
        assert_eq!(said(value_labels(0.0, 2_000.0, false, None)), ["0", "1K", "2K"]);
        assert_eq!(said(value_labels(0.0, 100.0, true, None)), ["0%", "50%", "100%"]);
        assert_eq!(value_labels(0.0, 1.0, false, Some(0.0)), [(0.0, "0".to_owned())], "a chart whose values are all one value labels that value once");
        let start = widget_data::date::HOUR_EPOCH + 24 * 365 * 1937;
        assert_eq!(day_labels(start, start + 1).len(), 1, "a battle within one day names its day once: {:?}", day_labels(start, start + 1));
        assert_eq!(day_labels(start, start + 24 * 10).len(), 3);
    }

    #[test]
    fn a_damage_lane_takes_the_game_label_without_its_value_placeholders() {
        assert_eq!(title_words("  By light guns: $NUM|.0H$ ($RATIO|%.0H$)\n"), "Light Guns");
        assert_eq!(title_words("By depth charges:  ()"), "Depth Charges", "placeholders the reader already dropped leave no colon or brackets");
        assert_eq!(title_words("Torpedoes"), "Torpedoes");
    }
}
