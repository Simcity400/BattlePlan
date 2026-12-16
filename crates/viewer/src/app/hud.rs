use crate::controls::{Frame, flight, walker};
use dashboard_core::protocol::CameraMode;
use eframe::egui::{self, Rect};
use viewer_runtime::map_frame::{self, Card, Key, Row};

const CARD_AUTO_HIDE: f64 = 3.0;
pub(super) const CHOOSE_START: &str = "Choose a spot";

pub(crate) use chrome_controls::style::{Overlay as OverlayStyle, standalone_look as default_look};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AircraftHud {
    Free,
    Loading(String),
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
        marker: Option<egui::Pos2>,
    },
    Active {
        active: ActiveHud,
        captured: bool,
    },
}

#[derive(Clone, Debug)]
struct KeyNames {
    w: String,
    a: String,
    s: String,
    d: String,
    q: String,
    e: String,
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
            q: scan_label(0x10, layout, "Q"),
            e: scan_label(0x12, layout, "E"),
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
    }

    pub(super) fn leave(&mut self) {
        let key_names = self.key_names.take();
        *self = Self {
            key_names,
            ..Self::default()
        };
    }

    pub(super) fn observe(&mut self, _active: &ActiveHud, _controls: &Frame, now: f64) {
        if self.card_open {
            let until = *self.card_dismiss_at.get_or_insert(now + CARD_AUTO_HIDE);
            if now >= until {
                self.card_open = false;
            }
        }
    }

    pub(super) fn marks(
        &mut self,
        ctx: &egui::Context,
        rect: Rect,
        state: &HudState,
        now: f64,
        _style: &OverlayStyle,
    ) -> Option<map_frame::Hud> {
        if rect.width() < 80.0 || rect.height() < 60.0 {
            return None;
        }
        match state {
            HudState::StartPick { mode, marker } => {
                let mode_name = match mode {
                    CameraMode::Walk => "Walk",
                    _ => "Fly",
                };
                let rows = vec![row(vec![k("Click")], "Start here"), row(vec![k("Esc")], "Cancel")];
                Some(map_frame::Hud { marker: *marker, pill: None, card: Some(Card { title: mode_name.into(), subtitle: format!("· {CHOOSE_START}"), metric: None, warn: false, rows }) })
            }
            HudState::Active { active, captured } => {
                let card = self.card_open.then(|| {
                    if let Some(until) = self.card_dismiss_at {
                        ctx.request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.0)));
                    }
                    card_content(active, *captured, &self.key_names())
                });
                card.map(|card| map_frame::Hud { marker: None, pill: None, card: Some(card) })
            }
        }
    }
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
            scale_limit,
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
            let metric = Some(format!("Size {}{}", format_multiplier(*scale), limit_note(*scale_limit, "Smallest", "Largest")));
            let mut rows = vec![
                row(vec![k(&names.w), k(&names.a), k(&names.s), k(&names.d)], "Move"),
                row(vec![k("Space")], "Jump"),
                row(vec![k("Ctrl")], "Sprint"),
                row(vec![k("Space"), k("Space")], "Fly / Stop Flying"),
                row(vec![k(&names.q), k(&names.e)], "Grow / Shrink"),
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
            speed, aircraft, speed_limit,
        } => {
            let (subtitle, warn) = match aircraft {
                AircraftHud::Free => ("· Free Camera".to_owned(), false),
                AircraftHud::Loading(_) => ("· Loading Aircraft".to_owned(), false),
                AircraftHud::Refused(_) => ("· Aircraft Unavailable".to_owned(), true),
            };
            let metric = Some(format!("Speed {}{}", format_multiplier(*speed), limit_note(*speed_limit, "Slowest", "Fastest")));
            let rows = vec![
                row(vec![k(&names.w), k(&names.a), k(&names.s), k(&names.d)], "Move"),
                row(vec![k("Space")], "Up"),
                row(vec![k("Ctrl")], "Boost"),
                row(vec![k("Shift")], "Down"),
                row(vec![k(&names.q), k(&names.e), note("Wheel")], "Slower / Faster"),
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
                row(vec![k(&names.w), k(&names.s)], "Climb / Dive"),
                row(vec![k(&names.a), k(&names.d)], "Turn"),
                row(vec![k(&names.q), k(&names.e)], "Slow Down / Speed Up"),
                row(vec![k("Mouse")], match view { flight::View::Chase => "Orbit", flight::View::Nose => "Look Around" }),
                row(vec![k(&names.c)], "Center Camera"),
                row(vec![k("Ctrl")], "Boost"),
                row(vec![k(&names.v)], next_view),
            ];
            ("Fly".into(), subtitle, None, false, rows)
        }
    }
}

fn limit_note(limit: Option<bool>, low: &'static str, high: &'static str) -> String {
    limit.map_or_else(String::new, |at_high| format!(" · {}", if at_high { high } else { low }))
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
    fn controls_hide_even_if_the_user_never_moves() {
        let mut hud = Hud::default();
        let active = ActiveHud::Walk { view: walker::View::First, gait: walker::Gait::Ground, scale: 1.0, scale_limit: None, figure_missing: false };
        hud.enter_mode();
        hud.observe(&active, &Frame::default(), 10.0);
        assert!(hud.card_open);
        let capture = Frame { captured: true, ..Frame::default() };
        hud.observe(&active, &capture, 10.0 + CARD_AUTO_HIDE);
        assert!(!hud.card_open);
        hud.observe(&active, &Frame::default(), 14.0);
        assert!(!hud.card_open, "releasing the pointer does not reopen the hint");
        hud.enter_mode();
        assert!(hud.card_open, "a new entry shows the controls");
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
    fn a_walk_without_its_figure_warns_in_the_entry_hint() {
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
        assert!(marks.pill.is_none(), "no separate status menu");
        let card = marks.card.expect("the card is open on entering the mode");
        assert!(card.warn, "the card's subtitle warns too");
        assert_eq!(hud.marks(&egui::Context::default(), Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(79.0, 360.0)), &state, 10.2, &OverlayStyle::default()), None, "a map too small for the HUD shows none");
    }
}
