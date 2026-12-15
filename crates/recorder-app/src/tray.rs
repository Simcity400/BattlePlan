use crate::{
    host::{AppEvent, Host},
    panel::Area,
    snapshot::{Light, Phase, Snapshot, Top},
    words,
};
use std::cell::RefCell;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, GetDC, HGDIOBJ, ReleaseDC},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Shell::{
            NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_ERROR, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT, NINF_KEY,
            NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
            NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, FindWindowW, GWLP_USERDATA, GetMessageTime, GetWindowLongPtrW, HICON,
            HMENU, ICONINFO, MENUINFO, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MIM_STYLE, MNS_NOCHECK, PostMessageW, RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow,
            SetMenuDefaultItem, SetMenuInfo, SetWindowLongPtrW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_CONTEXTMENU, WM_NULL, WM_SETTINGCHANGE,
            WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
};

const TOOLTIP_UNITS: usize = 127;
const ICON_SIZE: u32 = 32;
const ICON_ID: u32 = 1;
const CALLBACK: u32 = WM_APP + 1;
const CLASS: &str = "BattlePlanRecorderTray";
const SHOW_MESSAGE: &str = "BattlePlan.Recorder.Show";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Show,
    OpenBattlePlan,
    Start,
    Save,
    Discard,
    Quit,
}

impl Item {
    const ALL: [Item; 6] = [Item::Show, Item::OpenBattlePlan, Item::Start, Item::Save, Item::Discard, Item::Quit];

    fn id(self) -> usize {
        self as usize + 1
    }

    fn from_id(id: usize) -> Option<Self> {
        Self::ALL.into_iter().find(|item| item.id() == id)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tray {
    pub revision: u64,
    pub light: Light,
    pub tooltip: String,
    pub can_start: bool,
    pub can_stop: bool,
    pub saving: bool,
}

impl Default for Tray {
    fn default() -> Self {
        Self {
            revision: 0,
            light: Light::Idle,
            tooltip: tooltip(&Snapshot::default()),
            can_start: false,
            can_stop: false,
            saving: false,
        }
    }
}

fn newer(wanted: &mut Tray, next: Tray) -> bool {
    if next.revision < wanted.revision {
        return false;
    }
    *wanted = next;
    true
}

pub fn show(host: &Host, next: Tray) {
    if newer(&mut host.tray(), next) {
        host.send(AppEvent::Tray);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Item(Item, bool),
    Stop,
    Saving,
    Rule,
}

pub fn menu(tray: &Tray) -> [Entry; 6] {
    let record = if tray.can_stop {
        Entry::Stop
    } else if tray.saving {
        Entry::Saving
    } else {
        Entry::Item(Item::Start, tray.can_start)
    };
    [Entry::Item(Item::Show, true), Entry::Item(Item::OpenBattlePlan, true), Entry::Rule, record, Entry::Rule, Entry::Item(Item::Quit, true)]
}

fn label(item: Item) -> &'static str {
    match item {
        Item::Show => "Show BattlePlan Recorder",
        Item::OpenBattlePlan => "Open BattlePlan",
        Item::Start => "Start Recording",
        Item::Save => "Save",
        Item::Discard => "Discard\u{2026}",
        Item::Quit => "Quit",
    }
}

pub fn show_running() -> bool {
    let (class, name) = (wide(CLASS), wide(SHOW_MESSAGE));
    // SAFETY: both names are valid wide strings; a null window name matches any title.
    unsafe {
        let window = FindWindowW(class.as_ptr(), std::ptr::null());
        let message = RegisterWindowMessageW(name.as_ptr());
        !window.is_null() && message != 0 && PostMessageW(window, message, 0, 0) != 0
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

struct Context {
    send: Box<dyn Fn(AppEvent)>,
    shown: RefCell<Shown>,
    taskbar_created: u32,
    show: u32,
}

struct Shown {
    tray: Tray,
    light_taskbar: bool,
    icon: HICON,
}

pub struct NotifyIcon {
    hwnd: HWND,
    context: Box<Context>,
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: ICON_ID, ..NOTIFYICONDATAW::default() }
}

fn with_tip(data: &mut NOTIFYICONDATAW, text: &str) {
    let units: Vec<u16> = text.encode_utf16().take(TOOLTIP_UNITS).collect();
    data.szTip[..units.len()].copy_from_slice(&units);
    data.uFlags |= NIF_TIP | NIF_SHOWTIP;
}

fn add(hwnd: HWND, shown: &Shown) -> std::io::Result<()> {
    let mut added = data(hwnd);
    added.uFlags = NIF_MESSAGE | NIF_ICON;
    added.uCallbackMessage = CALLBACK;
    added.hIcon = shown.icon;
    with_tip(&mut added, &shown.tray.tooltip);
    // SAFETY: the structure is fully initialised and sized for the call.
    if unsafe { Shell_NotifyIconW(NIM_ADD, &raw const added) } == 0 {
        return Err(std::io::Error::other("Windows refused the notification-area icon"));
    }
    added.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    // SAFETY: as above; only the version is read.
    unsafe { Shell_NotifyIconW(NIM_SETVERSION, &raw const added) };
    Ok(())
}

impl NotifyIcon {
    pub fn create(send: Box<dyn Fn(AppEvent)>) -> std::io::Result<Self> {
        let class = wide(CLASS);
        // SAFETY: a null name asks for this executable's own module.
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let registered = WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(procedure), hInstance: instance, lpszClassName: class.as_ptr(), ..WNDCLASSEXW::default() };
        // SAFETY: the class structure and its name outlive the call.
        if unsafe { RegisterClassExW(&raw const registered) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: the class was registered above. The window is top-level and hidden, so it hears the broadcast Explorer sends when it restarts.
        let hwnd = unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), class.as_ptr(), WS_POPUP, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null()) };
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let (name, show_name) = (wide("TaskbarCreated"), wide(SHOW_MESSAGE));
        let tray = Tray::default();
        let light_taskbar = crate::startup::light_taskbar();
        let icon = icon(tray.light, light_taskbar);
        // SAFETY: both names are valid wide strings.
        let (taskbar_created, show) = unsafe { (RegisterWindowMessageW(name.as_ptr()), RegisterWindowMessageW(show_name.as_ptr())) };
        let context = Box::new(Context { send, shown: RefCell::new(Shown { tray, light_taskbar, icon }), taskbar_created, show });
        // SAFETY: the context is boxed and outlives the window, which `drop` destroys first.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&raw const *context) as isize) };
        let notify = Self { hwnd, context };
        add(hwnd, &notify.context.shown.borrow())?;
        Ok(notify)
    }

    pub fn follow(&self, wanted: &Tray) {
        let light_taskbar = crate::startup::light_taskbar();
        let mut shown = self.context.shown.borrow_mut();
        let mut changed = data(self.hwnd);
        if (shown.tray.light, shown.light_taskbar) != (wanted.light, light_taskbar) {
            let icon = icon(wanted.light, light_taskbar);
            changed.uFlags |= NIF_ICON;
            changed.hIcon = icon;
            if !shown.icon.is_null() {
                // SAFETY: the previous icon was made by this module and is replaced below.
                unsafe { DestroyIcon(shown.icon) };
            }
            shown.icon = icon;
            shown.light_taskbar = light_taskbar;
        }
        if shown.tray.tooltip != wanted.tooltip {
            with_tip(&mut changed, &wanted.tooltip);
        }
        shown.tray = wanted.clone();
        // SAFETY: the structure is fully initialised and sized for the call.
        if changed.uFlags != 0 && unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const changed) } == 0 {
            eprintln!("Tray icon could not change: {}", std::io::Error::last_os_error());
        }
    }

    pub fn anchor(&self) -> Option<Area> {
        anchor(self.hwnd)
    }

    pub fn notify(&self, text: &str) {
        let mut shown = data(self.hwnd);
        shown.uFlags = NIF_INFO;
        let fill = |to: &mut [u16], text: &str| {
            let units: Vec<u16> = text.encode_utf16().take(to.len() - 1).collect();
            to[..units.len()].copy_from_slice(&units);
        };
        fill(&mut shown.szInfoTitle, app_update::recorder_name());
        fill(&mut shown.szInfo, text);
        shown.dwInfoFlags = NIIF_ERROR;
        // SAFETY: the structure is fully initialised and sized for the call.
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const shown) } == 0 {
            eprintln!("Windows didn’t show the recorder’s notification: {}", std::io::Error::last_os_error());
        }
    }
}

impl Drop for NotifyIcon {
    fn drop(&mut self) {
        let removed = data(self.hwnd);
        // SAFETY: the icon and window were made by `create`; the window forgets its context before it is destroyed.
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &raw const removed);
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            DestroyWindow(self.hwnd);
            let icon = self.context.shown.borrow().icon;
            if !icon.is_null() {
                DestroyIcon(icon);
            }
        }
    }
}

fn anchor(hwnd: HWND) -> Option<Area> {
    let identifier = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: hwnd, uID: ICON_ID, ..NOTIFYICONIDENTIFIER::default() };
    let mut rect = RECT::default();
    // SAFETY: both structures are valid for the call.
    let found = unsafe { Shell_NotifyIconGetRect(&raw const identifier, &raw mut rect) } >= 0;
    found.then(|| Area { x: rect.left, y: rect.top, width: rect.right - rect.left, height: rect.bottom - rect.top })
}

fn without_check_column(menu: HMENU) {
    let style = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_STYLE, dwStyle: MNS_NOCHECK, ..MENUINFO::default() };
    // SAFETY: the menu handle is live and the structure sized for the call.
    if unsafe { SetMenuInfo(menu, &raw const style) } == 0 {
        eprintln!("Tray menu kept its check mark column: {}", std::io::Error::last_os_error());
    }
}

fn append(menu: HMENU, item: Item, enabled: bool) {
    append_text(menu, item.id(), label(item), enabled);
}

fn append_text(menu: HMENU, id: usize, text: &str, enabled: bool) {
    let text = wide(text);
    let flags = if enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
    // SAFETY: the menu is live and the text outlives the call, which copies it.
    unsafe { AppendMenuW(menu, flags, id, text.as_ptr()) };
}

fn choose(hwnd: HWND, tray: &Tray, at: POINT) -> Option<Item> {
    // SAFETY: menus made here are destroyed below, after the modal choice returns; a submenu attached to its parent is destroyed with it.
    unsafe {
        let menu = CreatePopupMenu();
        let stop = CreatePopupMenu();
        if menu.is_null() || stop.is_null() {
            return None;
        }
        let mut attached = false;
        for entry in self::menu(tray) {
            match entry {
                Entry::Item(item, enabled) => append(menu, item, enabled),
                Entry::Stop => {
                    append(stop, Item::Save, true);
                    append(stop, Item::Discard, true);
                    let text = wide("Stop Recording");
                    AppendMenuW(menu, MF_STRING | MF_POPUP, stop as usize, text.as_ptr());
                    attached = true;
                }
                Entry::Saving => append_text(menu, 0, "Saving\u{2026}", false),
                Entry::Rule => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                }
            }
        }
        SetMenuDefaultItem(menu, Item::Show.id() as u32, 0);
        without_check_column(menu);
        without_check_column(stop);
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenuEx(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, hwnd, std::ptr::null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        if !attached {
            DestroyMenu(stop);
        }
        DestroyMenu(menu);
        usize::try_from(chosen).ok().and_then(Item::from_id)
    }
}

fn signed_words(value: usize) -> POINT {
    POINT { x: i32::from(value as u16 as i16), y: i32::from((value >> 16) as u16 as i16) }
}

extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the pointer is the boxed context `create` stored, or null before and after its life.
    let context = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Context).as_ref() };
    let Some(context) = context else {
        // SAFETY: the default procedure accepts any message for this window.
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    };
    if message == context.show {
        (context.send)(AppEvent::Open { prompted: false });
        return 0;
    }
    if message == context.taskbar_created {
        if let Err(error) = add(hwnd, &context.shown.borrow()) {
            eprintln!("The tray icon couldn’t come back after Explorer restarted: {error}");
        }
        return 0;
    }
    match message {
        CALLBACK => {
            let event = (lparam & 0xffff) as u32;
            if event == NIN_BALLOONUSERCLICK {
                (context.send)(AppEvent::Open { prompted: false });
            } else if event == NIN_SELECT {
                // SAFETY: reads when the message being handled was posted; no arguments.
                let clicked = unsafe { GetMessageTime() } as u32;
                (context.send)(AppEvent::Toggle(anchor(hwnd), clicked));
            } else if event == NIN_SELECT | NINF_KEY {
                (context.send)(AppEvent::Menu(Item::Show));
            } else if event == WM_CONTEXTMENU {
                let tray = context.shown.borrow().tray.clone();
                if let Some(item) = choose(hwnd, &tray, signed_words(wparam)) {
                    (context.send)(AppEvent::Menu(item));
                }
            }
            0
        }
        WM_SETTINGCHANGE => {
            (context.send)(AppEvent::Tray);
            // SAFETY: as above.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        // SAFETY: as above.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn icon(light: Light, light_taskbar: bool) -> HICON {
    let pixels = icon_pixels(light, ICON_SIZE, light_taskbar);
    let side = ICON_SIZE as i32;
    let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..BITMAPINFOHEADER::default() };
    let info = BITMAPINFO { bmiHeader: header, ..BITMAPINFO::default() };
    let mask = vec![0_u8; (ICON_SIZE.div_ceil(16) * 2 * ICON_SIZE) as usize];
    // SAFETY: the bitmap's bits are written within the size the section was made with, and every handle made here is released before returning.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let mut bits = std::ptr::null_mut();
        let colour = CreateDIBSection(screen, &raw const info, DIB_RGB_COLORS, &raw mut bits, std::ptr::null_mut(), 0);
        ReleaseDC(std::ptr::null_mut(), screen);
        if colour.is_null() || bits.is_null() {
            return std::ptr::null_mut();
        }
        let out = std::slice::from_raw_parts_mut(bits.cast::<u8>(), pixels.len());
        for (to, from) in out.chunks_exact_mut(4).zip(pixels.chunks_exact(4)) {
            to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
        }
        let mask = CreateBitmap(side, side, 1, 1, mask.as_ptr().cast());
        let made = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: colour };
        let icon = CreateIconIndirect(&raw const made);
        DeleteObject(colour as HGDIOBJ);
        DeleteObject(mask as HGDIOBJ);
        icon
    }
}

pub fn tooltip(snapshot: &Snapshot) -> String {
    tooltip_for(snapshot, false)
}

enum Line {
    Plain(String),
    Named(&'static str, String),
}

fn line(snapshot: &Snapshot, saving_to_quit: bool) -> Line {
    let named = |state: &'static str| match snapshot.name.clone() {
        Some(name) => Line::Named(state, name),
        None => Line::Plain(state.to_owned()),
    };
    if saving_to_quit {
        return Line::Plain("Saving, Then Quitting".into());
    }
    match snapshot.top() {
        Top::Error(notice) | Top::Warning(notice) => Line::Plain(notice.quantity.as_ref().map_or_else(|| notice.title.clone(), |quantity| format!("{} \u{b7} {quantity}", notice.title))),
        Top::Question(prompt) => Line::Plain(words::prompt_title(prompt.quitting, prompt.discarding, snapshot.continued).to_owned()),
        Top::Waiting => match snapshot.waiting_name.clone() {
            Some(name) => Line::Named("Waiting To Save", name),
            None => Line::Plain("Waiting To Save".into()),
        },
        Top::Behind(hours) => Line::Plain(format!("Falling Behind \u{b7} {}", words::hours_text(hours))),
        Top::UnknownBuild => Line::Plain("Unrecognised Game Build".into()),
        Top::Phase(Phase::Waiting) => Line::Plain(words::phase_name(Phase::Waiting).into()),
        Top::Phase(Phase::Discarded) => Line::Plain(words::phase_name(Phase::Discarded).into()),
        Top::Phase(phase) => named(words::phase_name(phase)),
    }
}

pub fn tooltip_for(snapshot: &Snapshot, saving_to_quit: bool) -> String {
    let head = app_update::recorder_name();
    let units = |text: &str| text.encode_utf16().count();
    let text = match line(snapshot, saving_to_quit) {
        Line::Plain(text) => text,
        Line::Named(state, name) => {
            let lead = format!("{state} \u{b7} ");
            let room = TOOLTIP_UNITS.saturating_sub(units(head) + 1 + units(&lead));
            format!("{lead}{}", cut(&name, room))
        }
    };
    let room = TOOLTIP_UNITS.saturating_sub(units(head) + 1);
    format!("{head}\n{}", cut(&text, room))
}

fn cut(text: &str, room: usize) -> String {
    if text.encode_utf16().count() <= room {
        return text.to_owned();
    }
    if room == 0 {
        return String::new();
    }
    let mut units = 0;
    let mut cut: String = text
        .chars()
        .take_while(|character| {
            units += character.len_utf16();
            units < room
        })
        .collect();
    cut.push('\u{2026}');
    cut
}

const RED: [u8; 3] = [0xe5, 0x48, 0x4d];
const AMBER: [u8; 3] = [0xf2, 0xa5, 0x16];
const BADGE_INK: [u8; 3] = [0x1b, 0x1b, 0x1b];
const WHITE: [u8; 3] = [0xff, 0xff, 0xff];
const BADGE: (f64, f64, f64) = (12.0, 12.0, 4.1);
const KNOCKOUT: f64 = 5.4;
const RING: f64 = 6.4;
const RING_HALF: f64 = 0.75;

fn on_ring(x: f64, y: f64) -> bool {
    let distance = (x - 8.0).hypot(y - 8.0);
    (RING - RING_HALF..=RING + RING_HALF).contains(&distance)
}

fn on_arc(x: f64, y: f64) -> bool {
    on_ring(x, y) && (x - 8.0).atan2(8.0 - y).to_degrees().rem_euclid(360.0) <= 90.0
}

fn in_disc(x: f64, y: f64, (cx, cy, radius): (f64, f64, f64)) -> bool {
    (x - cx).hypot(y - cy) <= radius
}

fn in_capsule(x: f64, y: f64, (ax, ay): (f64, f64), (bx, by): (f64, f64), width: f64) -> bool {
    let (dx, dy) = (bx - ax, by - ay);
    let along = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - (ax + along * dx)).hypot(y - (ay + along * dy)) <= width / 2.0
}

fn badge(light: Light) -> Option<[u8; 3]> {
    match light {
        Light::Attention | Light::RecordingAttention => Some(AMBER),
        Light::Error => Some(RED),
        _ => None,
    }
}

fn badge_mark(light: Light, size: u32, x: f64, y: f64) -> Option<[u8; 3]> {
    match light {
        Light::Attention | Light::RecordingAttention => (in_capsule(x, y, (12.0, 10.25), (12.0, 12.05), 1.1) || in_disc(x, y, (12.0, 13.8, 0.62))).then_some(BADGE_INK),
        Light::Error if size <= 16 => in_capsule(x, y, (10.4, 12.0), (13.6, 12.0), 1.3).then_some(WHITE),
        Light::Error => (in_capsule(x, y, (10.65, 10.65), (13.35, 13.35), 1.15) || in_capsule(x, y, (13.35, 10.65), (10.65, 13.35), 1.15)).then_some(WHITE),
        _ => None,
    }
}

fn base(light: Light, ink: [u8; 3], x: f64, y: f64) -> Option<([u8; 3], f64)> {
    let live = matches!(light, Light::Recording | Light::RecordingAttention);
    let mut found = None;
    if light == Light::Saving {
        if on_ring(x, y) {
            found = Some((ink, 0.3));
        }
        if on_arc(x, y) || in_disc(x, y, (8.0, 8.0, 2.6)) {
            found = Some((ink, 1.0));
        }
        return found;
    }
    if on_ring(x, y) {
        found = Some((ink, 1.0));
    }
    if in_disc(x, y, (8.0, 8.0, if live { RING - RING_HALF } else { 2.6 })) {
        found = Some((if live { RED } else { ink }, 1.0));
    }
    found
}

pub fn icon_pixels(light: Light, size: u32, light_taskbar: bool) -> Vec<u8> {
    const SAMPLES: u32 = 6;
    let ink: [u8; 3] = if light_taskbar { [0x1b, 0x1b, 0x1b] } else { [0xff, 0xff, 0xff] };
    let marked = badge(light);
    let scale = 16.0 / f64::from(size);
    let mut pixels = vec![0; (size * size * 4) as usize];
    for py in 0..size {
        for px in 0..size {
            let mut sum = [0.0_f64; 4];
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = (f64::from(px) + (f64::from(sx) + 0.5) / f64::from(SAMPLES)) * scale;
                    let y = (f64::from(py) + (f64::from(sy) + 0.5) / f64::from(SAMPLES)) * scale;
                    let knocked = marked.is_some() && in_disc(x, y, (BADGE.0, BADGE.1, KNOCKOUT));
                    let mut shown = if knocked { None } else { base(light, ink, x, y) };
                    if let Some(ground) = marked.filter(|_| in_disc(x, y, BADGE)) {
                        shown = Some((badge_mark(light, size, x, y).unwrap_or(ground), 1.0));
                    }
                    if let Some((colour, alpha)) = shown {
                        for channel in 0..3 {
                            sum[channel] += f64::from(colour[channel]) * alpha;
                        }
                        sum[3] += alpha;
                    }
                }
            }
            if sum[3] <= 0.0 {
                continue;
            }
            let at = ((py * size + px) * 4) as usize;
            for channel in 0..3 {
                pixels[at + channel] = (sum[channel] / sum[3]) as u8;
            }
            pixels[at + 3] = (255.0 * sum[3] / f64::from(SAMPLES * SAMPLES)) as u8;
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fault::Notice;

    #[test]
    fn a_tray_state_computed_earlier_but_published_later_never_replaces_a_newer_one() {
        let question = Tray { revision: 5, tooltip: "BattlePlan Recorder\nQuit BattlePlan Recorder?".into(), ..Tray::default() };
        let mut wanted = Tray::default();
        assert!(newer(&mut wanted, question.clone()), "the tray thread publishes the Quit question");
        assert!(!newer(&mut wanted, Tray { revision: 4, ..Tray::default() }), "a worker\u{2019}s status from before the Quit arrives after it");
        assert_eq!(wanted, question, "and the tray keeps the question");
        let saving = Snapshot { phase: Phase::Waiting, ..Snapshot::default() };
        assert_eq!(tooltip_for(&saving, true), format!("{}\nSaving, Then Quitting", app_update::recorder_name()));
    }

    #[test]
    fn the_menu_offers_start_only_when_permitted_and_stop_with_save_and_discard_only_while_recording() {
        let idle = Tray { can_start: false, ..Tray::default() };
        assert_eq!(menu(&idle), [Entry::Item(Item::Show, true), Entry::Item(Item::OpenBattlePlan, true), Entry::Rule, Entry::Item(Item::Start, false), Entry::Rule, Entry::Item(Item::Quit, true)]);
        let ready = Tray { can_start: true, ..Tray::default() };
        assert_eq!(menu(&ready)[3], Entry::Item(Item::Start, true));
        let recording = Tray { can_stop: true, ..Tray::default() };
        assert_eq!(menu(&recording)[3], Entry::Stop, "Stop Recording opens Save and Discard");
        let saving = Tray { saving: true, ..Tray::default() };
        assert_eq!(menu(&saving)[3], Entry::Saving, "Saving\u{2026} stands greyed while saving");
        assert_eq!(label(Item::Show), "Show BattlePlan Recorder");
        assert_eq!(label(Item::Discard), "Discard\u{2026}", "Discard opens the question in the card");
        for item in Item::ALL {
            assert_eq!(Item::from_id(item.id()), Some(item), "every chosen command maps back to its item");
        }
        assert_eq!(Item::from_id(0), None, "a menu closed without a choice chooses nothing");
    }

    #[test]
    fn a_long_tooltip_ends_in_an_ellipsis_within_the_notification_areas_limit() {
        let snapshot = Snapshot { phase: Phase::Saved, name: Some("Nederland \u{1f1f3}\u{1f1f1} ".repeat(20)), ..Snapshot::default() };
        let text = tooltip(&snapshot);
        assert!(text.encode_utf16().count() <= TOOLTIP_UNITS);
        assert!(text.starts_with(&format!("{}\nSaved \u{b7} Nederland \u{1f1f3}\u{1f1f1}", app_update::recorder_name())));
        assert!(text.ends_with('\u{2026}'), "only the name is cut");
    }

    #[test]
    fn a_long_recording_name_leaves_room_for_the_state_and_the_top_state_takes_line_two() {
        let name = app_update::recorder_name();
        let long = "Kestrel Union Grand Campaign With A Very Long Name That Goes On And On 1936\u{2013}1948 (Multiplayer)".repeat(2);
        let recording = Snapshot { phase: Phase::Recording, name: Some(long), session_key: Some(1), ..Snapshot::default() };
        let text = tooltip(&recording);
        assert!(text.starts_with(&format!("{name}\nRecording \u{b7} Kestrel Union")) && text.ends_with('\u{2026}') && text.encode_utf16().count() <= TOOLTIP_UNITS, "{text}");
        let asking = Snapshot { prompt: Some(crate::panel::Prompt { id: 1, quitting: true, discarding: false, session_key: 1 }), behind: Some(14), ..recording.clone() };
        assert_eq!(tooltip(&asking), format!("{name}\nQuit BattlePlan Recorder?"), "the question wins over the lag");
        let failed = Snapshot { problem: Some(Notice::failed("Hours Not Recorded").quantity("2 Hours")), ..asking.clone() };
        assert_eq!(tooltip(&failed), format!("{name}\nHours Not Recorded \u{b7} 2 Hours"), "an error wins over a question");
        assert_eq!(tooltip(&Snapshot { behind: Some(14), ..recording.clone() }), format!("{name}\nFalling Behind \u{b7} 14 Hours"));
        assert_eq!(tooltip(&Snapshot { build_warning: Some("x".into()), ..recording.clone() }), format!("{name}\nUnrecognised Game Build"));
        assert_eq!(tooltip(&Snapshot { waiting: 1, waiting_name: Some("Ostmark 1936\u{2013}1939".into()), ..recording.clone() }), format!("{name}\nWaiting To Save \u{b7} Ostmark 1936\u{2013}1939"));
        assert_eq!(tooltip(&Snapshot { name: Some("Nederland".into()), ..Snapshot::default() }), format!("{name}\nWaiting For The Game"));
        for snapshot in [recording, asking, failed] {
            let text = tooltip(&snapshot);
            assert!(text.encode_utf16().count() <= TOOLTIP_UNITS && !text.contains("Click") && text.lines().count() == 2, "{text}");
        }
    }

    fn fixture(name: &str) -> (u32, Vec<u8>) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join("tray-icons").join(name);
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba, "{name}");
        pixels.truncate(info.buffer_size());
        (info.width, pixels)
    }

    #[test]
    fn every_state_draws_its_signed_off_icon_with_a_shape_badge_at_both_sizes_on_both_taskbars() {
        let states = [(Light::Idle, "idle"), (Light::Recording, "recording"), (Light::Saving, "saving"), (Light::Attention, "attention"), (Light::RecordingAttention, "rec-attention"), (Light::Error, "error")];
        for (light, state) in states {
            for (light_taskbar, taskbar) in [(true, "light"), (false, "dark")] {
                for size in [16, 32] {
                    let name = format!("{state}-{taskbar}-{size}.png");
                    let (width, expected) = fixture(&name);
                    assert_eq!(width, size, "{name}");
                    let drawn = icon_pixels(light, size, light_taskbar);
                    let worst = drawn.chunks_exact(4).zip(expected.chunks_exact(4)).map(|(ours, theirs)| {
                        let alpha = i32::from(ours[3]).abs_diff(i32::from(theirs[3]));
                        let colour = if ours[3].min(theirs[3]) < 32 { 0 } else { (0..3).map(|channel| i32::from(ours[channel]).abs_diff(i32::from(theirs[channel]))).max().unwrap_or(0) };
                        alpha.max(colour)
                    }).max().unwrap_or(0);
                    assert!(worst <= 6, "{name}: a pixel differs by {worst}");
                }
            }
        }
        let at = |pixels: &[u8], size: u32, (x, y): (u32, u32)| pixels[((y * size + x) * 4) as usize..][..4].to_vec();
        let attention = icon_pixels(Light::Attention, 32, true);
        let error = icon_pixels(Light::Error, 32, true);
        assert_eq!(&at(&attention, 32, (24, 22))[..3], &BADGE_INK, "attention carries a dark \u{201c}!\u{201d}");
        assert_eq!(&at(&error, 32, (24, 24))[..3], &WHITE, "error carries a white \u{d7}");
        assert_eq!(&at(&error, 32, (24, 18))[..3], &RED, "the \u{d7} leaves the badge red above its centre");
        let bar = icon_pixels(Light::Error, 16, true);
        assert!(at(&bar, 16, (11, 11))[..3].iter().all(|channel| *channel > 0xc0), "16 px hints the cross to a white bar");
        let idle = icon_pixels(Light::Idle, 32, false);
        assert!(idle.chunks_exact(4).filter(|pixel| pixel[3] > 0).all(|pixel| pixel[..3] == [0xff, 0xff, 0xff]), "idle is the taskbar ink, never green");
    }
}
