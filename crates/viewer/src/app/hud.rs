use crate::controls::{Frame, flight, walker};
use dashboard_core::protocol::CameraMode;
use eframe::egui::{self, Rect};
use viewer_runtime::map_frame::{self, Card, Key, Row};

const CARD_AUTO_HIDE: f64 = 3.0;
const PILL_DWELL: f64 = 1.2;
pub(super) const CHOOSE_START: &str = "Choose Starting Position";

pub(crate) use chrome_controls::style::{Overlay as OverlayStyle, standalone_look as default_look};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AircraftHud {
    Free,
    Loading(String),
    Ready(String),
    Refused(String),
}

#[derive(Clone, Debug)]
pub(super) enum ActiveHud {
    Walk {
        view: walker::View,
        gait: walker::Gait,
        scale: f32,
        scale_limit: Option<bool>,
        figure_missing: bool,
    },
    FlyFree {
        speed: f32,
        speed_limit: Option<bool>,
        aircraft: AircraftHud,
    },
    FlyAircraft {
        title: String,
        view: flight::View,
    },
}

pub(super) enum HudState {
    StartPick {
        mode: CameraMode,
    },
    Active {
        active: ActiveHud,
        captured: bool,
    },
}

#[derive(Clone, Debug)]
struct Pill {
    text: String,
    warning: bool,
    shown_at: f64,
    last_asked: f64,
}

#[derive(Clone, Debug)]
struct KeyNames {
    w: String,
    a: String,
    s: String,
    d: String,
    equals: String,
    minus: String,
    zero: String,
    v: String,
    c: String,
}

impl KeyNames {
    fn detect(layout: isize) -> Self {
        Self {
            w: scan_label(0x11, layout, "W"),
            a: scan_label(0x1e, layout, "A"),
            s: scan_label(0x1f, layout, "S"),
            d: scan_label(0x20, layout, "D"),
            equals: scan_label(0x0d, layout, "="),
            minus: scan_label(0x0c, layout, "−"),
            zero: scan_label(0x0b, layout, "0"),
            v: scan_label(0x2f, layout, "V"),
            c: scan_label(0x2e, layout, "C"),
        }
    }
}

#[cfg(any(windows, test))]
fn decoded_key_label(written: i32, out: &[u16]) -> Option<String> {
    if written == 0 {
        return None;
    }
    let count = written.unsigned_abs() as usize;
    if count > out.len() {
        return None;
    }
    let slice = &out[..count];
    let len = slice.iter().position(|&unit| unit == 0).unwrap_or(slice.len());
    let text = String::from_utf16_lossy(&slice[..len])
        .trim()
        .to_uppercase();
    if text.is_empty() || text.chars().count() > 4 || text.chars().any(char::is_control) {
        return None;
    }
    Some(if text == "-" { "−".to_owned() } else { text })
}

#[cfg(windows)]
fn scan_label(scan: u32, layout: isize, fallback: &str) -> String {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyNameTextW, HKL, MAPVK_VSC_TO_VK_EX, MapVirtualKeyExW, ToUnicodeEx,
    };
    let hkl = layout as HKL;
    if !hkl.is_null() {
        // SAFETY: `MapVirtualKeyExW` and `ToUnicodeEx` take valid buffers, a zeroed 256-byte key
        // state array, flag `4` so kernel dead-key state is untouched, and a valid HKL handle.
        let vk = unsafe { MapVirtualKeyExW(scan, MAPVK_VSC_TO_VK_EX, hkl) };
        if vk != 0 {
            let state = [0u8; 256];
            let mut out = [0u16; 8];
            // SAFETY: `state` has 256 bytes and `out` is a valid writable UTF-16 slice.
            let written = unsafe {
                ToUnicodeEx(vk, scan, state.as_ptr(), out.as_mut_ptr(), out.len() as i32, 4, hkl)
            };
            if let Some(label) = decoded_key_label(written, &out) {
                return label;
            }
        }
    }
    let mut buffer = [0u16; 32];
    let lparam = (scan << 16) as i32;
    // SAFETY: `buffer` is a valid writable UTF-16 slice and its length fits in `i32`.
    let written = unsafe { GetKeyNameTextW(lparam, buffer.as_mut_ptr(), buffer.len() as i32) };
    if written > 0 && (written as usize) <= buffer.len() {
        let name = String::from_utf16_lossy(&buffer[..written as usize])
            .trim()
            .to_owned();
        if !name.is_empty() && name.chars().count() <= 4 {
            return if name == "-" {
                "−".to_owned()
            } else {
                name
            };
        }
    }
    fallback.to_owned()
}

#[cfg(not(windows))]
fn scan_label(_scan: u32, _layout: isize, fallback: &str) -> String {
    fallback.to_owned()
}

#[cfg(windows)]
fn current_layout() -> isize {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    // SAFETY: Win32 window and layout queries accept null or a foreground HWND and return thread/HKL handles.
    unsafe {
        let hwnd = GetForegroundWindow();
        let thread = if hwnd.is_null() {
            0
        } else {
            GetWindowThreadProcessId(hwnd, std::ptr::null_mut())
        };
        GetKeyboardLayout(thread) as isize
    }
}

#[cfg(not(windows))]
fn current_layout() -> isize {
    0
}

#[derive(Default)]
pub(super) struct Hud {
    card_open: bool,
    card_dismiss_at: Option<f64>,
    pill: Option<Pill>,
    was_captured: bool,
    last_walk_view: Option<walker::View>,
    last_walk_gait: Option<walker::Gait>,
    last_walk_scale: Option<f32>,
    last_fly_view: Option<flight::View>,
    last_free_speed: Option<f32>,
    last_aircraft: Option<AircraftHud>,
    key_names: Option<(isize, KeyNames)>,
}

impl Hud {
    fn key_names(&mut self) -> KeyNames {
        let layout = current_layout();
        match &self.key_names {
            Some((cached, names)) if *cached == layout => names.clone(),
            _ => {
                let names = KeyNames::detect(layout);
                self.key_names = Some((layout, names.clone()));
                names
            }
        }
    }
    pub(super) fn enter_mode(&mut self) {
        self.card_open = true;
        self.card_dismiss_at = None;
        self.pill = None;
        self.was_captured = false;
        self.last_walk_view = None;
        self.last_walk_gait = None;
        self.last_walk_scale = None;
        self.last_fly_view = None;
        self.last_free_speed = None;
        self.last_aircraft = None;
    }

    pub(super) fn leave(&mut self) {
        let key_names = self.key_names.take();
        *self = Self {
            key_names,
            ..Self::default()
        };
    }

    fn show_pill(&mut self, text: String, warning: bool, now: f64) {
        let shown_at = self
            .pill
            .as_ref()
            .filter(|pill| now < pill.last_asked + PILL_DWELL)
            .map_or(now, |pill| pill.shown_at);
        self.pill = Some(Pill {
            text,
            warning,
            shown_at,
            last_asked: now,
        });
    }

    pub(super) fn observe(&mut self, active: &ActiveHud, controls: &Frame, now: f64) {
        if self.was_captured && !controls.captured {
            self.card_open = true;
            self.card_dismiss_at = None;
        }
        self.was_captured = controls.captured;
        if self.card_open {
            if self.card_dismiss_at.is_none() && controls.moved_or_looked() {
                self.card_dismiss_at = Some(now + CARD_AUTO_HIDE);
            }
            if self.card_dismiss_at.is_some_and(|at| now >= at) {
                self.card_open = false;
                self.card_dismiss_at = None;
            }
        }
        match active {
            ActiveHud::Walk {
                view,
                gait,
                scale,
                scale_limit,
                figure_missing,
            } => {
                self.last_fly_view = None;
                self.last_free_speed = None;
                self.last_aircraft = None;
                if let Some(previous) = self.last_walk_scale
                    && ((scale - previous).abs() / previous.max(1e-5)) > 1e-3
                {
                    let suffix = match scale_limit {
                        Some(false) => " · Smallest",
                        Some(true) => " · Largest",
                        None => "",
                    };
                    self.show_pill(
                        format!("Size {}{suffix}", format_multiplier(*scale)),
                        false,
                        now,
                    );
                }
                if let Some(previous) = self.last_walk_view
                    && previous != *view
                {
                    match view {
                        walker::View::First => self.show_pill("First Person".into(), false, now),
                        walker::View::Third if *figure_missing => {
                            self.show_pill("Third Person · Figure Not Drawn".into(), true, now)
                        }
                        walker::View::Third => self.show_pill("Third Person".into(), false, now),
                    }
                }
                if let Some(previous) = self.last_walk_gait {
                    let was_flying = previous == walker::Gait::Flying;
                    let now_flying = *gait == walker::Gait::Flying;
                    if !was_flying && now_flying {
                        self.show_pill("Flying".into(), false, now);
                    } else if was_flying && !now_flying {
                        self.show_pill("Walking".into(), false, now);
                    }
                }
                self.last_walk_scale = Some(*scale);
                self.last_walk_view = Some(*view);
                self.last_walk_gait = Some(*gait);
            }
            ActiveHud::FlyFree {
                speed,
                speed_limit,
                aircraft,
            } => {
                self.last_walk_view = None;
                self.last_walk_gait = None;
                self.last_walk_scale = None;
                self.last_fly_view = None;
                if let Some(previous) = self.last_free_speed
                    && ((speed - previous).abs() / previous.max(1e-5)) > 1e-3
                {
                    let suffix = match speed_limit {
                        Some(false) => " · Slowest",
                        Some(true) => " · Fastest",
                        None => "",
                    };
                    self.show_pill(
                        format!("Speed {}{suffix}", format_multiplier(*speed)),
                        false,
                        now,
                    );
                }
                if self.last_aircraft.as_ref() != Some(aircraft) {
                    match (self.last_aircraft.as_ref(), aircraft) {
                        (Some(_), AircraftHud::Free) => {
                            self.show_pill("Free Camera".into(), false, now);
                        }
                        (_, AircraftHud::Refused(_)) => {
                            self.show_pill("Aircraft Unavailable · Free Camera".into(), true, now);
                        }
                        _ => {}
                    }
                }
                self.last_free_speed = Some(*speed);
                self.last_aircraft = Some(aircraft.clone());
            }
            ActiveHud::FlyAircraft { title, view } => {
                self.last_walk_view = None;
                self.last_walk_gait = None;
                self.last_walk_scale = None;
                self.last_free_speed = None;
                let badge = AircraftHud::Ready(title.clone());
                if self.last_aircraft.as_ref() != Some(&badge) {
                    if self.last_aircraft.is_some() {
                        self.show_pill(format!("Flying {title}"), false, now);
                    }
                    self.last_aircraft = Some(badge);
                }
                if let Some(previous) = self.last_fly_view
                    && previous != *view
                {
                    let label = match view {
                        flight::View::Chase => "Chase View",
                        flight::View::Nose => "Nose View",
                    };
                    self.show_pill(label.into(), false, now);
                }
                self.last_fly_view = Some(*view);
            }
        }
    }

    pub(super) fn marks(
        &mut self,
        ctx: &egui::Context,
        rect: Rect,
        state: &HudState,
        now: f64,
        style: &OverlayStyle,
    ) -> Option<map_frame::Hud> {
        if rect.width() < 80.0 || rect.height() < 60.0 {
            return None;
        }
        match state {
            HudState::StartPick { mode } => {
                let mode_name = match mode {
                    CameraMode::Walk => "Walk",
                    _ => "Fly",
                };
                let rows = vec![row(vec![k("Click")], "Place Start"), row(vec![k("Esc")], "Back To Map")];
                Some(map_frame::Hud { pill: None, card: Some(Card { title: mode_name.into(), subtitle: format!("· {CHOOSE_START}"), metric: None, warn: false, rows }) })
            }
            HudState::Active { active, captured } => {
                if self
                    .pill
                    .as_ref()
                    .is_some_and(|pill| pill_expired(pill, now, style))
                {
                    self.pill = None;
                }
                let pill = self.pill.as_ref().and_then(|pill| {
                    let alpha = pill_alpha(pill, now, style);
                    ctx.request_repaint();
                    (alpha > 0.0).then(|| map_frame::Pill { text: pill.text.clone(), warning: pill.warning, alpha })
                });
                let card = self.card_open.then(|| {
                    let names = self.key_names();
                    if self.card_dismiss_at.is_some() {
                        ctx.request_repaint();
                    }
                    card_content(active, *captured, &names)
                });
                Some(map_frame::Hud { pill, card })
            }
        }
    }
}

fn fades(style: &OverlayStyle) -> (f64, f64) {
    if style.reduced { (0.0, 0.0) } else { (style.fade_in, style.fade_out) }
}

fn pill_leaves(pill: &Pill, style: &OverlayStyle) -> f64 {
    let (fade_in, _) = fades(style);
    pill.last_asked.max(pill.shown_at + fade_in) + PILL_DWELL
}

fn pill_expired(pill: &Pill, now: f64, style: &OverlayStyle) -> bool {
    now >= pill_leaves(pill, style) + fades(style).1
}

fn pill_alpha(pill: &Pill, now: f64, style: &OverlayStyle) -> f32 {
    let (fade_in, fade_out) = fades(style);
    let leaves = pill_leaves(pill, style);
    let rising = if fade_in > 0.0 { ((now - pill.shown_at).max(0.0) / fade_in).clamp(0.0, 1.0) } else { 1.0 };
    let falling = if now < leaves { 1.0 } else if fade_out > 0.0 { (1.0 - (now - leaves) / fade_out).clamp(0.0, 1.0) } else { 0.0 };
    rising.min(falling) as f32
}

fn k(text: impl Into<String>) -> Key {
    Key::Cap(text.into())
}

fn note(text: impl Into<String>) -> Key {
    Key::Note(text.into())
}

fn row(keys: Vec<Key>, label: impl Into<String>) -> Row {
    Row {
        keys,
        label: label.into(),
    }
}

fn card_content(active: &ActiveHud, captured: bool, names: &KeyNames) -> Card {
    let (title, subtitle, metric, warn, mut rows) = card_parts(active, names);
    rows.extend(if captured {
        vec![row(vec![k("Esc")], "Release Pointer"), row(vec![k("F12")], "Next Camera")]
    } else {
        vec![row(vec![k("Click")], "Look Around"), row(vec![k("F12")], "Next Camera")]
    });
    Card { title, subtitle, metric, warn, rows }
}

fn card_parts(
    active: &ActiveHud,
    names: &KeyNames,
) -> (String, String, Option<String>, bool, Vec<Row>) {
    match active {
        ActiveHud::Walk {
            view,
            gait,
            scale,
            figure_missing,
            ..
        } => {
            let view_name = match view {
                walker::View::First => "First Person",
                walker::View::Third if *figure_missing => "Third Person · Figure Not Drawn",
                walker::View::Third => "Third Person",
            };
            let warn = *view == walker::View::Third && *figure_missing;
            let subtitle = if *gait == walker::Gait::Flying {
                format!("· {view_name} · Flying")
            } else {
                format!("· {view_name}")
            };
            let toggle_label = match view {
                walker::View::First => "Third Person",
                walker::View::Third => "First Person",
            };
            let metric = Some(format!("Size {}", format_multiplier(*scale)));
            let mut rows = vec![
                row(vec![k(&names.w), k(&names.a), k(&names.s), k(&names.d)], "Move"),
                row(vec![k("Space")], "Jump"),
                row(vec![k("Ctrl")], "Sprint"),
                row(vec![k("Space"), k("Space")], "Fly / Stop Flying"),
                row(vec![k(&names.equals), k(&names.minus)], "Grow / Shrink"),
                row(vec![k("Space"), k("Shift")], "Up / Down While Flying"),
                row(vec![k(&names.zero)], "Normal Size"),
                row(vec![k(&names.v)], toggle_label),
            ];
            if *view == walker::View::Third {
                rows.push(row(vec![k("Wheel")], "Camera Distance"));
            }
            ("Walk".into(), subtitle, metric, warn, rows)
        }
        ActiveHud::FlyFree {
            speed, aircraft, ..
        } => {
            let (subtitle, warn) = match aircraft {
                AircraftHud::Free => ("· Free Camera".to_owned(), false),
                AircraftHud::Loading(_) => ("· Loading Aircraft".to_owned(), false),
                AircraftHud::Refused(_) => ("· Aircraft Unavailable".to_owned(), true),
                AircraftHud::Ready(_) => ("· Free Camera".to_owned(), false),
            };
            let metric = Some(format!("Speed {}", format_multiplier(*speed)));
            let rows = vec![
                row(vec![k(&names.w), k(&names.a), k(&names.s), k(&names.d)], "Move"),
                row(vec![k("Space")], "Up"),
                row(vec![k("Ctrl")], "Boost"),
                row(vec![k("Shift")], "Down"),
                row(vec![k(&names.equals), k(&names.minus), note("Wheel")], "Speed"),
                row(vec![k(&names.zero)], "Starting Speed"),
            ];
            ("Fly".into(), subtitle, metric, warn, rows)
        }
        ActiveHud::FlyAircraft { title, view } => {
            let (view_label, next_view) = match view {
                flight::View::Chase => ("Chase View", "Nose View"),
                flight::View::Nose => ("Nose View", "Chase View"),
            };
            let subtitle = format!("· {title} · {view_label}");
            let rows = vec![
                row(vec![k(&names.w), k(&names.s)], "Throttle"),
                row(vec![k("Mouse"), k("←"), k("→"), k("↑"), k("↓")], "Steer"),
                row(vec![k(&names.a), k(&names.d)], "Turn"),
                row(vec![k(&names.c), note("Hold")], "Look Around"),
                row(vec![k("Ctrl")], "Boost"),
                row(vec![k(&names.v)], next_view),
            ];
            ("Fly".into(), subtitle, None, false, rows)
        }
    }
}

pub(super) fn format_multiplier(value: f32) -> String {
    if !value.is_finite() || value <= 0.0 {
        return "×1.0".into();
    }
    if value >= 10.0 {
        format!("×{value:.0}")
    } else if value >= 1.0 {
        format!("×{value:.1}")
    } else {
        let digits = (-value.log10().floor()) as usize + 1;
        format!("×{value:.prec$}", prec = digits.min(6))
    }
}

pub(super) fn model_label(name: &str) -> String {
    let mut base = name.trim();
    loop {
        let lower = base.to_ascii_lowercase();
        let next = if lower.ends_with("_entity") || lower.ends_with("-entity") {
            &base[..base.len() - 7]
        } else if lower.ends_with("_mesh") || lower.ends_with("-mesh") {
            &base[..base.len() - 5]
        } else {
            break;
        };
        base = next;
    }
    let words: Vec<&str> = base
        .split(|ch: char| ch == '_' || ch == '-' || ch == '.' || ch.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect();
    if words.is_empty() {
        return "Aircraft".into();
    }
    let joined = words.join(" ");
    let mut chars = joined.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "Aircraft".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipliers_format_as_integer_one_decimal_or_two_significant_figures() {
        assert_eq!(format_multiplier(140.4), "×140");
        assert_eq!(format_multiplier(10.0), "×10");
        assert_eq!(format_multiplier(2.5), "×2.5");
        assert_eq!(format_multiplier(1.0), "×1.0");
        assert_eq!(format_multiplier(0.25), "×0.25");
        assert_eq!(format_multiplier(0.0123), "×0.012");
    }

    #[test]
    fn model_labels_strip_entity_and_mesh_suffixes() {
        assert_eq!(
            model_label("ENG_fighter_equipment_1_entity"),
            "ENG fighter equipment 1"
        );
        assert_eq!(model_label("jet_mesh"), "Jet");
        assert_eq!(model_label("_entity"), "Aircraft");
    }

    #[test]
    fn new_status_pill_survives_its_initial_frame_and_expires_after_fade_out() {
        let mut hud = Hud::default();
        let active = ActiveHud::Walk {
            view: walker::View::First,
            gait: walker::Gait::Ground,
            scale: 1.0,
            scale_limit: None,
            figure_missing: false,
        };
        hud.observe(&active, &Frame::default(), 10.0);
        assert!(hud.pill.is_none());
        let toggled = ActiveHud::Walk {
            view: walker::View::Third,
            gait: walker::Gait::Ground,
            scale: 1.0,
            scale_limit: None,
            figure_missing: false,
        };
        hud.observe(&toggled, &Frame::default(), 10.0);
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(800.0, 600.0));
        let paint_at = |hud: &mut Hud, now: f64| {
            let state = HudState::Active {
                active: toggled.clone(),
                captured: true,
            };
            hud.marks(&ctx, rect, &state, now, &OverlayStyle::default())
        };
        paint_at(&mut hud, 10.0);
        let pill = hud
            .pill
            .as_ref()
            .expect("pill survives its zero-opacity initial paint frame");
        assert_eq!(pill.text, "Third Person");
        let style = OverlayStyle::default();
        assert_eq!(pill_alpha(pill, 10.0, &style), 0.0);
        let risen = 10.0 + style.fade_in;
        assert_eq!(pill_alpha(pill, risen + PILL_DWELL - 0.01, &style), 1.0, "the dwell starts once the pill has faded in");
        paint_at(&mut hud, 10.0 + style.fade_in * 0.5);
        assert!(hud.pill.is_some());
        assert!(pill_alpha(hud.pill.as_ref().unwrap(), 10.0 + style.fade_in * 0.5, &style) > 0.0);
        let still = OverlayStyle { reduced: true, ..style };
        let held = hud.pill.clone().expect("the pill is shown");
        assert_eq!((pill_alpha(&held, 10.0, &still), pill_alpha(&held, 10.0 + PILL_DWELL - 0.01, &still), pill_alpha(&held, 10.0 + PILL_DWELL, &still)), (1.0, 1.0, 0.0), "Reduced Motion shows and hides the pill with no fade");
        paint_at(&mut hud, risen + PILL_DWELL + style.fade_out);
        assert!(hud.pill.is_none());
    }

    #[test]
    fn decoded_key_label_handles_ordinary_and_dead_keys() {
        assert_eq!(decoded_key_label(1, &[b'z' as u16, 0]), Some("Z".to_owned()));
        assert_eq!(decoded_key_label(1, &[b'-' as u16, 0]), Some("−".to_owned()));
        assert_eq!(decoded_key_label(-1, &[0x00B4, 0]), Some("´".to_owned()));
        assert_eq!(decoded_key_label(-1, &[0, 0]), None);
        assert_eq!(decoded_key_label(0, &[b'a' as u16]), None);
    }

    #[test]
    fn a_walk_without_its_figure_warns_in_both_its_pill_and_its_card() {
        let mut hud = Hud::default();
        hud.enter_mode();
        let walk = |view| ActiveHud::Walk {
            view,
            gait: walker::Gait::Ground,
            scale: 1.0,
            scale_limit: None,
            figure_missing: true,
        };
        hud.observe(&walk(walker::View::First), &Frame::default(), 10.0);
        hud.observe(&walk(walker::View::Third), &Frame::default(), 10.0);
        let state = HudState::Active { active: walk(walker::View::Third), captured: false };
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(640.0, 360.0));
        let marks = hud.marks(&egui::Context::default(), rect, &state, 10.2, &OverlayStyle::default()).expect("a map this large shows the HUD");
        let pill = marks.pill.expect("the view change shows a pill");
        assert_eq!((pill.text.as_str(), pill.warning), ("Third Person · Figure Not Drawn", true));
        let card = marks.card.expect("the card is open on entering the mode");
        assert!(card.warn, "the card's subtitle warns too");
        assert_eq!(hud.marks(&egui::Context::default(), Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(79.0, 360.0)), &state, 10.2, &OverlayStyle::default()), None, "a map too small for the HUD shows none");
    }
}
