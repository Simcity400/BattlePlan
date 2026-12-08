use crate::controls::{Device, Frame, flight, walker};
use dashboard_core::protocol::{CameraMode, GamepadButton};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, StrokeKind, Vec2};
use scene_style::{ColourRole, FamilyStyles, Scale, Theme, Tokens, TypeRole};

const CARD_AUTO_HIDE: f64 = 3.0;
const PILL_DWELL: f64 = 1.2;
pub(super) const CHOOSE_START: &str = "Choose Starting Position";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OverlayStyle {
    pub(crate) plate: Color32,
    pub(crate) border: Color32,
    pub(crate) divider: Color32,
    pub(crate) ink: Color32,
    pub(crate) quiet_ink: Color32,
    pub(crate) key_fill: Color32,
    pub(crate) key_border: Color32,
    pub(crate) warning_mark: Color32,
    pub(crate) warning_ink: Color32,
    pub(crate) error_ink: Color32,
    pub(crate) ring_outer: Color32,
    pub(crate) ring_inner: Color32,
    pub(crate) title_size: f32,
    pub(crate) body_size: f32,
    pub(crate) label_size: f32,
    pub(crate) pill_pad_x: f32,
    pub(crate) pill_pad_y: f32,
    pub(crate) pill_radius: f32,
    pub(crate) pill_height: f32,
    pub(crate) fade_in: f64,
    pub(crate) fade_out: f64,
    pub(crate) reduced: bool,
}

pub(crate) fn default_look() -> (Tokens, FamilyStyles) {
    let scale = Scale::new(1.0).expect("unit scale");
    (Tokens::resolve(Theme::dark(), scale), FamilyStyles::at(scale))
}

fn role_colour(tokens: &Tokens, role: ColourRole) -> Color32 {
    let c = tokens.colour(role);
    Color32::from_rgba_unmultiplied(c.srgb.r, c.srgb.g, c.srgb.b, scene_style::pack_alpha(c.alpha))
}

impl OverlayStyle {
    pub(crate) fn from_theme(tokens: &Tokens, styles: &FamilyStyles, reduced: bool) -> Self {
        let c = &styles.chrome;
        let plate = role_colour(tokens, c.overlay_plate);
        let ink = role_colour(tokens, c.overlay_ink);
        Self {
            plate,
            border: role_colour(tokens, c.overlay_line),
            divider: role_colour(tokens, c.divider_line),
            ink,
            quiet_ink: role_colour(tokens, c.overlay_quiet_ink),
            key_fill: role_colour(tokens, c.button_band),
            key_border: role_colour(tokens, c.control_line),
            warning_mark: role_colour(tokens, c.warning_mark),
            warning_ink: role_colour(tokens, c.warning_ink),
            error_ink: role_colour(tokens, c.negative_ink),
            ring_outer: plate,
            ring_inner: ink,
            title_size: tokens.type_scale.get(TypeRole::BodyStrong).size,
            body_size: tokens.type_scale.get(TypeRole::Body).size,
            label_size: tokens.type_scale.get(TypeRole::Label).size,
            pill_pad_x: c.notice_pad_x,
            pill_pad_y: c.popover_compact_pad,
            pill_radius: tokens.radius.get(c.overlay_radius),
            pill_height: c.button_small_height,
            fade_in: f64::from(tokens.motion.overlay_in.seconds()),
            fade_out: f64::from(tokens.motion.overlay_out.seconds()),
            reduced,
        }
    }
}

impl Default for OverlayStyle {
    fn default() -> Self {
        let (tokens, styles) = default_look();
        Self::from_theme(&tokens, &styles, false)
    }
}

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
        pad_connected: bool,
    },
    Active {
        active: ActiveHud,
        captured: bool,
        device: Device,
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
        if controls.pad.pressed(GamepadButton::Start) {
            self.card_open = !self.card_open;
            self.card_dismiss_at = None;
        }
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

    pub(super) fn paint(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        points: f32,
        state: &HudState,
        now: f64,
        style: &OverlayStyle,
    ) {
        if rect.width() < 80.0 || rect.height() < 60.0 {
            return;
        }
        let painter = ui.painter().with_clip_rect(rect);
        let p = points.max(0.5);
        match state {
            HudState::StartPick {
                mode,
                pad_connected,
            } => {
                if *pad_connected {
                    paint_start_ring(&painter, rect.center(), p, style);
                }
                let mode_name = match mode {
                    CameraMode::Walk => "Walk",
                    _ => "Fly",
                };
                let mut rows = vec![row(vec![k("Click")], "Place Start"), row(vec![k("Esc")], "Back To Map")];
                if *pad_connected {
                    rows.extend([row(vec![b("A")], "Start At Ring"), row(vec![b("B")], "Back To Map")]);
                }
                let content = CardContent { title: mode_name.into(), subtitle: format!("· {CHOOSE_START}"), metric: None, warn: false, rows };
                paint_card(&painter, rect, rect.bottom() - 20.0 * p, content, p, style);
            }
            HudState::Active {
                active,
                captured,
                device,
            } => {
                let mut bottom = rect.bottom() - 20.0 * p;
                if self
                    .pill
                    .as_ref()
                    .is_some_and(|pill| pill_expired(pill, now, style))
                {
                    self.pill = None;
                }
                let pill_height = if let Some(pill) = &self.pill {
                    let alpha = pill_alpha(pill, now, style);
                    ui.ctx().request_repaint();
                    if alpha > 0.0 {
                        paint_pill(&painter, rect, bottom, &pill.text, pill.warning, alpha, p, style)
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                if pill_height > 0.0 {
                    bottom -= pill_height + 8.0 * p;
                }
                if self.card_open {
                    let names = self.key_names();
                    paint_card(&painter, rect, bottom, card_content(active, *captured, *device, &names), p, style);
                    if self.card_dismiss_at.is_some() {
                        ui.ctx().request_repaint();
                    }
                }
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

fn fade(colour: Color32, alpha: f32) -> Color32 {
    let [r, g, b, a] = colour.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (f32::from(a) * alpha).round() as u8)
}

fn paint_start_ring(painter: &egui::Painter, center: Pos2, p: f32, style: &OverlayStyle) {
    let radius = 9.0 * p;
    painter.circle_stroke(
        center,
        radius + 1.0 * p,
        Stroke::new(1.0 * p, style.ring_outer),
    );
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(2.0 * p, style.ring_inner),
    );
    painter.circle_filled(center, 1.5 * p, style.ring_inner);
}

#[expect(clippy::too_many_arguments, reason = "pill layout, bounds, warning flag, fade, scale and semantic overlay style")]
fn paint_pill(
    painter: &egui::Painter,
    bounds: Rect,
    bottom: f32,
    text: &str,
    warning: bool,
    alpha: f32,
    p: f32,
    style: &OverlayStyle,
) -> f32 {
    let font = FontId::proportional(style.body_size * p);
    let pad_x = style.pill_pad_x * p;
    let pad_y = style.pill_pad_y * p;
    let max_text = (bounds.width() - 4.0 * pad_x).max(120.0 * p);
    let ink = fade(style.ink, alpha);
    let galley = painter.layout(text.to_owned(), font, ink, max_text);
    let dot_space = if warning { pad_x } else { 0.0 };
    let width = (galley.size().x + dot_space + pad_x * 2.0).min(bounds.width() - pad_x * 2.0);
    let height = (galley.size().y + pad_y * 2.0).max(style.pill_height * p);
    let rect = Rect::from_min_size(
        Pos2::new(bounds.center().x - width * 0.5, bottom - height),
        Vec2::new(width, height),
    );
    painter.rect(
        rect,
        CornerRadius::same((style.pill_radius * p).round().clamp(0.0, f32::from(u8::MAX)) as u8),
        fade(style.plate, alpha),
        Stroke::new(1.0 * p, fade(style.border, alpha)),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + pad_x;
    if warning {
        painter.circle_filled(
            Pos2::new(x + 3.0 * p, rect.center().y),
            3.0 * p,
            fade(style.warning_mark, alpha),
        );
        x += dot_space;
    }
    let text_pos = Pos2::new(x, rect.center().y - galley.size().y * 0.5);
    painter.galley(text_pos, galley, ink);
    height
}

#[derive(Clone)]
enum Token {
    Key(String),
    Pad(String),
    Note(String),
}

struct Row {
    tokens: Vec<Token>,
    label: String,
}

fn k(text: impl Into<String>) -> Token {
    Token::Key(text.into())
}

fn b(text: impl Into<String>) -> Token {
    Token::Pad(text.into())
}

fn note(text: impl Into<String>) -> Token {
    Token::Note(text.into())
}

fn row(tokens: Vec<Token>, label: impl Into<String>) -> Row {
    Row {
        tokens,
        label: label.into(),
    }
}

struct CardContent {
    title: String,
    subtitle: String,
    metric: Option<String>,
    warn: bool,
    rows: Vec<Row>,
}

fn paint_card(
    painter: &egui::Painter,
    bounds: Rect,
    bottom: f32,
    content: CardContent,
    p: f32,
    style: &OverlayStyle,
) {
    let CardContent { title, subtitle, metric, warn: warn_sub, rows } = content;

    let two_cols = bounds.width() >= 520.0 * p;
    let pad = 12.0 * p;
    let col_gap = 24.0 * p;
    let row_gap = 6.0 * p;
    let row_h = 20.0 * p;
    let key_col = 96.0 * p;
    let col_w = key_col + 128.0 * p;
    let inner_w = if two_cols {
        (col_w * 2.0 + col_gap).min(560.0 * p - pad * 2.0)
    } else {
        col_w
    }
    .min((bounds.width() - 24.0 * p - pad * 2.0).max(180.0 * p));
    let card_w = inner_w + pad * 2.0;

    let row_count = if two_cols {
        rows.len().div_ceil(2)
    } else {
        rows.len()
    };
    let head_h = 20.0 * p;
    let grid_h = if row_count == 0 {
        0.0
    } else {
        row_count as f32 * row_h + (row_count - 1) as f32 * row_gap
    };
    let card_h = pad + head_h + 8.0 * p + grid_h + pad;

    let rect = Rect::from_min_size(
        Pos2::new(bounds.center().x - card_w * 0.5, bottom - card_h),
        Vec2::new(card_w, card_h),
    );
    painter.rect(
        rect,
        CornerRadius::same((10.0 * p).round() as u8),
        style.plate,
        Stroke::new(1.0 * p, style.border),
        StrokeKind::Inside,
    );

    let left = rect.left() + pad;
    let mut y = rect.top() + pad;
    let title_galley = painter.layout_no_wrap(title, FontId::proportional(style.title_size * p), style.ink);
    let title_w = title_galley.size().x;
    painter.galley(Pos2::new(left, y), title_galley, style.ink);

    let metric_galley = metric.map(|metric| {
        painter.layout_no_wrap(metric, FontId::proportional(style.body_size * p), style.quiet_ink)
    });
    let metric_reserve = metric_galley
        .as_ref()
        .map_or(0.0, |galley| galley.size().x + 10.0 * p);
    if let Some(m_galley) = metric_galley {
        let mx = rect.right() - pad - m_galley.size().x;
        painter.galley(Pos2::new(mx, y + 1.0 * p), m_galley, style.quiet_ink);
    }

    if !subtitle.is_empty() {
        let mut sx = left + title_w + 6.0 * p;
        let max_right = rect.right() - pad - metric_reserve;
        if warn_sub && sx + 10.0 * p < max_right {
            painter.circle_filled(
                Pos2::new(sx + 3.0 * p, y + 7.5 * p),
                3.0 * p,
                style.warning_mark,
            );
            sx += 10.0 * p;
        }
        let avail = (max_right - sx).max(0.0);
        if avail >= 16.0 * p {
            let sub_font = FontId::proportional(style.body_size * p);
            let sub_galley = fit_single_line(painter, &subtitle, sub_font, style.quiet_ink, avail);
            painter.galley(Pos2::new(sx, y + 1.0 * p), sub_galley, style.quiet_ink);
        }
    }

    y += head_h + 8.0 * p;
    let slot_w = if two_cols {
        (inner_w - col_gap) * 0.5
    } else {
        inner_w
    };
    for (index, item) in rows.iter().enumerate() {
        let (col, r) = if two_cols {
            (index % 2, index / 2)
        } else {
            (0, index)
        };
        let rx = left + col as f32 * (slot_w + col_gap);
        let ry = y + r as f32 * (row_h + row_gap);
        paint_row(painter, rx, ry, row_h, key_col, item, p, style);
    }
}

fn fit_single_line(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= max_width {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut low, mut high) = (0usize, chars.len());
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        let candidate = format!("{}…", chars[..mid].iter().collect::<String>().trim_end());
        if painter
            .layout_no_wrap(candidate, font.clone(), color)
            .size()
            .x
            <= max_width
        {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let fitted = if low == 0 {
        "…".to_owned()
    } else {
        format!("{}…", chars[..low].iter().collect::<String>().trim_end())
    };
    painter.layout_no_wrap(fitted, font, color)
}

#[expect(clippy::too_many_arguments, reason = "row origin, geometry, key column, content, scale and semantic overlay style")]
fn paint_row(
    painter: &egui::Painter,
    x: f32,
    y: f32,
    row_h: f32,
    key_col: f32,
    item: &Row,
    p: f32,
    style: &OverlayStyle,
) {
    let mut cx = x;
    let cy = y + row_h * 0.5;
    let key_h = 18.0 * p;
    let key_font = FontId::proportional(style.label_size * p);
    for token in &item.tokens {
        match token {
            Token::Key(text) => {
                let galley = painter.layout_no_wrap(text.clone(), key_font.clone(), style.ink);
                let w = (galley.size().x + 9.0 * p).max(20.0 * p);
                let cap = Rect::from_min_size(Pos2::new(cx, cy - key_h * 0.5), Vec2::new(w, key_h));
                painter.rect(
                    cap,
                    CornerRadius::same((4.5 * p).round() as u8),
                    style.key_fill,
                    Stroke::new(1.0 * p, style.key_border),
                    StrokeKind::Inside,
                );
                painter.galley(
                    Pos2::new(cap.center().x - galley.size().x * 0.5, cy - galley.size().y * 0.5),
                    galley,
                    style.ink,
                );
                cx += w + 3.0 * p;
            }
            Token::Pad(text) => {
                let galley = painter.layout_no_wrap(text.clone(), key_font.clone(), style.ink);
                let w = (galley.size().x + 8.0 * p).max(key_h);
                let cap = Rect::from_min_size(Pos2::new(cx, cy - key_h * 0.5), Vec2::new(w, key_h));
                let radius = (key_h * 0.5).round() as u8;
                painter.rect(
                    cap,
                    CornerRadius::same(radius),
                    style.key_fill,
                    Stroke::new(1.0 * p, style.key_border),
                    StrokeKind::Inside,
                );
                painter.galley(
                    Pos2::new(cap.center().x - galley.size().x * 0.5, cy - galley.size().y * 0.5),
                    galley,
                    style.ink,
                );
                cx += w + 3.0 * p;
            }
            Token::Note(text) => {
                let galley = painter.layout_no_wrap(text.clone(), key_font.clone(), style.quiet_ink);
                let w = galley.size().x;
                painter.galley(Pos2::new(cx + 2.0 * p, cy - galley.size().y * 0.5), galley, style.quiet_ink);
                cx += w + 5.0 * p;
            }
        }
    }
    let label_x = (x + key_col).max(cx + 4.0 * p);
    painter.text(
        Pos2::new(label_x, cy),
        Align2::LEFT_CENTER,
        &item.label,
        FontId::proportional(style.body_size * p),
        style.ink,
    );
}

fn card_content(active: &ActiveHud, captured: bool, device: Device, names: &KeyNames) -> CardContent {
    let (title, subtitle, metric, warn, mut rows) = card_parts(active, device, names);
    rows.extend(match (device, captured) {
        (Device::Controller, _) => vec![row(vec![b("Menu")], "Show Or Hide This"), row(vec![b("View")], "Next Camera")],
        (Device::Keyboard, true) => vec![row(vec![k("Esc")], "Release Pointer"), row(vec![k("F12")], "Next Camera")],
        (Device::Keyboard, false) => vec![row(vec![k("Click")], "Look Around"), row(vec![k("F12")], "Next Camera")],
    });
    CardContent { title, subtitle, metric, warn, rows }
}

fn card_parts(
    active: &ActiveHud,
    device: Device,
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
            let mut rows = match device {
                Device::Keyboard => vec![
                    row(vec![k(&names.w), k(&names.a), k(&names.s), k(&names.d)], "Move"),
                    row(vec![k("Space")], "Jump"),
                    row(vec![k("Ctrl")], "Sprint"),
                    row(vec![k("Space"), k("Space")], "Fly / Stop Flying"),
                    row(vec![k(&names.equals), k(&names.minus)], "Grow / Shrink"),
                    row(vec![k("Space"), k("Shift")], "Up / Down While Flying"),
                    row(vec![k(&names.zero)], "Normal Size"),
                    row(vec![k(&names.v)], toggle_label),
                ],
                Device::Controller => vec![
                    row(vec![b("LS")], "Move · Press To Sprint"),
                    row(vec![b("A")], "Jump"),
                    row(vec![b("RS")], "Look · Press To Recentre"),
                    row(vec![b("A"), b("A")], "Fly / Stop Flying"),
                    row(vec![k("D-pad ↑↓")], "Grow / Shrink"),
                    row(vec![b("A"), b("B"), k("RT"), k("LT")], "Up / Down While Flying"),
                    row(vec![b("X")], "Normal Size"),
                    row(vec![b("Y")], toggle_label),
                ],
            };
            if *view == walker::View::Third {
                match device {
                    Device::Keyboard => rows.push(row(vec![k("Wheel")], "Camera Distance")),
                    Device::Controller => rows.push(row(vec![k("LB"), k("RB")], "Camera Distance")),
                }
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
            let rows = match device {
                Device::Keyboard => vec![
                    row(vec![k(&names.w), k(&names.a), k(&names.s), k(&names.d)], "Move"),
                    row(vec![k("Space")], "Up"),
                    row(vec![k("Ctrl")], "Boost"),
                    row(vec![k("Shift")], "Down"),
                    row(vec![k(&names.equals), k(&names.minus), note("Wheel")], "Speed"),
                    row(vec![k(&names.zero)], "Starting Speed"),
                ],
                Device::Controller => vec![
                    row(vec![b("LS")], "Move · Press To Boost"),
                    row(vec![b("A"), k("RT")], "Up"),
                    row(vec![b("RS")], "Look · Press To Level"),
                    row(vec![b("B"), k("LT")], "Down"),
                    row(vec![k("D-pad ↑↓")], "Speed"),
                    row(vec![b("X")], "Starting Speed"),
                ],
            };
            ("Fly".into(), subtitle, metric, warn, rows)
        }
        ActiveHud::FlyAircraft { title, view } => {
            let (view_label, next_view) = match view {
                flight::View::Chase => ("Chase View", "Nose View"),
                flight::View::Nose => ("Nose View", "Chase View"),
            };
            let subtitle = format!("· {title} · {view_label}");
            let rows = match device {
                Device::Keyboard => vec![
                    row(vec![k(&names.w), k(&names.s)], "Throttle"),
                    row(vec![k("Mouse"), k("←"), k("→"), k("↑"), k("↓")], "Steer"),
                    row(vec![k(&names.a), k(&names.d)], "Turn"),
                    row(vec![k(&names.c), note("Hold")], "Look Around"),
                    row(vec![k("Ctrl")], "Boost"),
                    row(vec![k(&names.v)], next_view),
                ],
                Device::Controller => vec![
                    row(vec![k("RT"), k("LT")], "Throttle"),
                    row(vec![b("LS")], "Steer · Press To Boost"),
                    row(vec![b("RS")], "Look Around"),
                    row(vec![b("A")], "Boost"),
                    row(vec![b("Y")], next_view),
                ],
            };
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
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let paint_at = |hud: &mut Hud, now: f64| {
            let state = HudState::Active {
                active: toggled.clone(),
                captured: true,
                device: Device::Keyboard,
            };
            let style = OverlayStyle::default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| hud.paint(ui, rect, 1.0, &state, now, &style),
            );
            output.textures_delta.clear();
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

    fn write_overlay_png(path: &std::path::Path, paint: impl FnMut(&mut egui::Ui)) {
        use eframe::{egui_wgpu, wgpu};

        let (width, height) = (640u32, 360u32);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(width as f32, height as f32));
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            paint,
        );
        let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [width, height],
            pixels_per_point: output.pixels_per_point,
        };
        let instance = crate::embed::instance();
        let gpu = crate::embed::Gpu::new(&instance, None).expect("wgpu device for overlay capture");
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut renderer = egui_wgpu::Renderer::new(&gpu.device, format, Default::default());
        for (id, deltas) in output.textures_delta.set.drain() {
            for delta in &deltas {
                renderer.update_texture(&gpu.device, &gpu.queue, id, delta);
            }
        }
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hud overlay capture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("hud overlay capture"),
            });
        let commands = renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, &jobs, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("hud overlay capture pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hud overlay readback"),
            size: u64::from(stride * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        gpu.queue.submit(commands.into_iter().chain([encoder.finish()]));
        let (sent, recv) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |res| drop(sent.send(res)));
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        recv.recv().unwrap().unwrap();
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        {
            let mapped = buffer.slice(..).get_mapped_range().unwrap();
            for row in mapped.chunks(stride as usize).take(height as usize) {
                rgba.extend_from_slice(&row[..(width * 4) as usize]);
            }
        }
        buffer.unmap();
        for id in output.textures_delta.free.drain() {
            renderer.free_texture(&id);
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let file = std::fs::File::create(path).unwrap();
        let mut png_enc = png::Encoder::new(std::io::BufWriter::new(file), width, height);
        png_enc.set_color(png::ColorType::Rgba);
        png_enc.set_depth(png::BitDepth::Eight);
        let mut writer = png_enc.write_header().unwrap();
        writer.write_image_data(&rgba).unwrap();
        writer.finish().unwrap();
    }

    #[test]
    fn hud_warning_pill_and_card_read_semantic_roles_and_stay_legible_over_land_and_water() {
        let composite = |fg: Color32, bg: [u8; 3]| -> scene_style::Srgb8 {
            let [r, g, b, a] = fg.to_srgba_unmultiplied();
            let alpha = f32::from(a) / 255.0;
            let mix = |f: u8, back: u8| {
                (f32::from(f) * alpha + f32::from(back) * (1.0 - alpha))
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            scene_style::Srgb8::new(mix(r, bg[0]), mix(g, bg[1]), mix(b, bg[2]))
        };
        let to_srgb = |c: Color32| {
            let [r, g, b, _] = c.to_srgba_unmultiplied();
            scene_style::Srgb8::new(r, g, b)
        };

        let mut hud = Hud::default();
        hud.enter_mode();
        let first = ActiveHud::Walk {
            view: walker::View::First,
            gait: walker::Gait::Ground,
            scale: 1.0,
            scale_limit: None,
            figure_missing: true,
        };
        hud.observe(&first, &Frame::default(), 10.0);
        let third = ActiveHud::Walk {
            view: walker::View::Third,
            gait: walker::Gait::Ground,
            scale: 1.0,
            scale_limit: None,
            figure_missing: true,
        };
        hud.observe(&third, &Frame::default(), 10.0);
        let state = HudState::Active {
            active: third,
            captured: false,
            device: Device::Keyboard,
        };
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 360.0));
        let scale = scene_style::Scale::new(1.0).unwrap();
        let styles = scene_style::FamilyStyles::at(scale);

        for (mode, suffix) in [(scene_style::Mode::Dark, "dark"), (scene_style::Mode::Light, "light")] {
            let tokens = scene_style::Tokens::resolve(scene_style::Theme::built_in(mode), scale);
            let style = OverlayStyle::from_theme(&tokens, &styles, false);
            if let Some(dir) = std::env::var_os("BATTLEPLAN_CAPTURES").map(std::path::PathBuf::from) {
                write_overlay_png(&dir.join(format!("map_overlay_{suffix}.png")), |ui| {
                    let mid = rect.center().x;
                    ui.painter().rect_filled(
                        Rect::from_min_max(rect.min, Pos2::new(mid, rect.max.y)),
                        CornerRadius::ZERO,
                        Color32::from_rgb(245, 245, 240),
                    );
                    ui.painter().rect_filled(
                        Rect::from_min_max(Pos2::new(mid, rect.min.y), rect.max),
                        CornerRadius::ZERO,
                        Color32::from_rgb(12, 24, 42),
                    );
                    crate::app::map_overlay(ui, rect, "overlay capture", 1.0, &style, |ui, _| {
                        ui.label("Loading map art...");
                        let warn = ui.visuals().warn_fg_color;
                        ui.colored_label(warn, "Partial recording: synthetic capture gap");
                        ui.colored_label(warn, viewer_gpu::gpu_contract::SOFTWARE_RENDERER_NOTICE);
                    });
                    hud.paint(ui, rect, 1.0, &state, 10.2, &style);
                });
            }

            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| {
                    crate::app::map_overlay(ui, rect, "overlay test", 1.0, &style, |ui, _| {
                        ui.colored_label(ui.visuals().warn_fg_color, "Partial recording:");
                    });
                    hud.paint(ui, rect, 1.0, &state, 10.2, &style);
                },
            );
            output.textures_delta.clear();
            let dots: Vec<Color32> = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Circle(circle) if circle.fill != Color32::TRANSPARENT => Some(circle.fill),
                    _ => None,
                })
                .collect();
            assert_eq!(dots.len(), 2, "{suffix}: both the warning pill and card draw a warning dot: {dots:?}");
            assert!(
                dots.iter().all(|&col| col == style.warning_mark),
                "{suffix}: warning dots must use semantic warning role {:?}, got {dots:?}",
                style.warning_mark
            );
            let plates = output
                .shapes
                .iter()
                .filter(|clipped| matches!(&clipped.shape, egui::Shape::Rect(shape) if shape.fill == style.plate))
                .count();
            assert!(plates >= 3, "{suffix}: overlay, pill and card plates must use semantic overlay plate {:?}", style.plate);
            let overlay_warn = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.job.text == "Partial recording:" => {
                        text.galley.job.sections.first().map(|s| s.format.color)
                    }
                    _ => None,
                });
            assert_eq!(overlay_warn, Some(style.warning_ink), "{suffix}: map overlay warning text follows text-warning");

            for (surface, bg) in [("land", [255, 255, 255]), ("water", [0, 0, 0])] {
                let plate = composite(style.plate, bg);
                let primary = scene_style::contrast_ratio(to_srgb(style.ink), plate);
                let quiet = scene_style::contrast_ratio(to_srgb(style.quiet_ink), plate);
                let warn_text = scene_style::contrast_ratio(to_srgb(style.warning_ink), plate);
                let warn_dot = scene_style::contrast_ratio(to_srgb(style.warning_mark), plate);
                assert!(primary >= 4.5, "{suffix}/{surface}: primary ink contrast {primary:.2} < 4.5");
                assert!(quiet >= 4.5, "{suffix}/{surface}: quiet ink contrast {quiet:.2} < 4.5");
                assert!(warn_text >= 4.5, "{suffix}/{surface}: warning text contrast {warn_text:.2} < 4.5");
                assert!(warn_dot >= 3.0, "{suffix}/{surface}: warning dot contrast {warn_dot:.2} < 3.0");
            }
        }
    }
}
