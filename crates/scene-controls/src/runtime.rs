use scene_marks::Fades;
use scene_style::{FamilyStyles, SpaceRole, Tokens};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measures {
    pub page_turn: f32,
    pub page_turn_hold: f32,
    pub wheel_gesture_ms: u64,
    pub frame_states: [f64; 3],
    pub usage_refresh: f64,
    pub battle_line: f32,
    pub dossier_line: f32,
    pub detail_row: f32,
    pub detail_scroll_pad: f32,
    pub table_row: f32,
    pub page_line: f32,
    pub header: f32,
}

impl Measures {
    pub fn of(tokens: &Tokens, styles: &FamilyStyles) -> Self {
        let seconds = |ms| f64::from(ms) / 1000.0;
        Self {
            page_turn: tokens.motion.page.seconds(),
            page_turn_hold: seconds(styles.chrome.page_turn_hold_ms) as f32,
            wheel_gesture_ms: u64::from(styles.chrome.wheel_gesture_ms),
            frame_states: [styles.frame.loading_label_delay_ms, styles.frame.held_badge_delay_ms, styles.frame.held_dim_ms].map(seconds),
            usage_refresh: seconds(styles.chrome.usage_refresh_ms),
            battle_line: styles.chrome.battle_scroll_step,
            dossier_line: styles.chrome.dossier_scroll_step,
            detail_row: styles.chrome.detail_row_height,
            detail_scroll_pad: styles.frame.rail_gap,
            table_row: styles.table.row_height.normal,
            page_line: tokens.space.get(SpaceRole::Xxl),
            header: styles.frame.header_height,
        }
    }
}

pub fn fades(tokens: &Tokens, interval: f32) -> Fades {
    if interval >= 1.0 / 60.0 {
        Fades { enter: tokens.motion.enter.seconds().min(interval), exit: tokens.motion.exit.seconds().min(interval) }
    } else {
        Fades::NONE
    }
}
