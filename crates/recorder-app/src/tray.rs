use crate::{
    host::{AppEvent, Host},
    panel::Area,
    snapshot::{Light, Phase, Snapshot},
    words,
};
use std::cell::RefCell;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, GetDC, HGDIOBJ, ReleaseDC},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Shell::{
            NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_ERROR, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4,
            NOTIFYICONDATAW,
            NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, GWLP_USERDATA, GetMessageTime, GetWindowLongPtrW, HICON, HMENU,
            ICONINFO, MENUINFO, MF_GRAYED, MF_POPUP, MF_STRING, MIM_STYLE, MNS_NOCHECK, PostMessageW, RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, SetMenuInfo,
            SetWindowLongPtrW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_CONTEXTMENU, WM_NULL, WM_SETTINGCHANGE, WNDCLASSEXW, WS_EX_TOOLWINDOW,
            WS_POPUP,
        },
    },
};

const TOOLTIP_UNITS: usize = 127;
const ICON_SIZE: u32 = 32;
const ICON_ID: u32 = 1;
const CALLBACK: u32 = WM_APP + 1;
const CLASS: &str = "BattlePlanRecorderTray";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Open,
    Start,
    Save,
    Discard,
    Quit,
}

impl Item {
    const ALL: [Item; 5] = [Item::Open, Item::Start, Item::Save, Item::Discard, Item::Quit];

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
}

impl Default for Tray {
    fn default() -> Self {
        Self {
            revision: 0,
            light: Light::Ready,
            tooltip: tooltip(&Snapshot::default()),
            can_start: false,
            can_stop: false,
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
}

pub fn menu(tray: &Tray) -> [Entry; 3] {
    let record = if tray.can_stop { Entry::Stop } else { Entry::Item(Item::Start, tray.can_start) };
    [Entry::Item(Item::Open, true), record, Entry::Item(Item::Quit, true)]
}

fn label(item: Item) -> &'static str {
    match item {
        Item::Open => "Open",
        Item::Start => "Start Recording",
        Item::Save => "Save",
        Item::Discard => "Discard",
        Item::Quit => "Quit",
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

struct Context {
    send: Box<dyn Fn(AppEvent)>,
    shown: RefCell<Shown>,
    taskbar_created: u32,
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
        let name = wide("TaskbarCreated");
        let tray = Tray::default();
        let light_taskbar = crate::startup::light_taskbar();
        let icon = icon(tray.light, light_taskbar);
        // SAFETY: the name is a valid wide string.
        let taskbar_created = unsafe { RegisterWindowMessageW(name.as_ptr()) };
        let context = Box::new(Context { send, shown: RefCell::new(Shown { tray, light_taskbar, icon }), taskbar_created });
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
    let text = wide(label(item));
    let flags = if enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
    // SAFETY: the menu is live and the text outlives the call, which copies it.
    unsafe { AppendMenuW(menu, flags, item.id(), text.as_ptr()) };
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
            }
        }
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
    if message == context.taskbar_created {
        if let Err(error) = add(hwnd, &context.shown.borrow()) {
            eprintln!("The tray icon couldn’t come back after Explorer restarted: {error}");
        }
        return 0;
    }
    match message {
        CALLBACK => {
            let event = (lparam & 0xffff) as u32;
            if event == NIN_SELECT {
                // SAFETY: reads when the message being handled was posted; no arguments.
                let clicked = unsafe { GetMessageTime() } as u32;
                (context.send)(AppEvent::Toggle(anchor(hwnd), clicked));
            } else if event == NIN_SELECT | NINF_KEY {
                (context.send)(AppEvent::Menu(Item::Open));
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

pub fn tooltip_for(snapshot: &Snapshot, saving_to_quit: bool) -> String {
    let state = if saving_to_quit { "Saving, Then Quitting" } else { words::phase_name(snapshot.phase) };
    let question = snapshot.prompt.map(|prompt| words::prompt_title(prompt.quitting, prompt.discarding).to_owned());
    let lag = snapshot.behind.filter(|_| snapshot.phase == Phase::Recording).map(words::lag_text);
    let problem = snapshot.problem.as_ref().map(|problem| problem.title.clone());
    let mut lines: Vec<String> = [question, lag, problem].into_iter().flatten().take(2).collect();
    if lines.is_empty() {
        let name = snapshot.name.as_deref().filter(|_| snapshot.phase != Phase::Waiting && !saving_to_quit);
        lines.push(name.map_or_else(|| state.to_owned(), |name| format!("{state} · {name}")));
    }
    let mut text = app_update::recorder_name().to_owned();
    let units = |text: &str| text.encode_utf16().count();
    for (at, line) in lines.iter().enumerate() {
        let later: usize = lines[at + 1..].iter().map(|line| units(line) + 1).sum();
        let room = TOOLTIP_UNITS.saturating_sub(units(&text) + 1 + later);
        text = format!("{text}\n{}", cut(line, room));
    }
    text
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
    cut.push('…');
    cut
}

fn dot_colour(light: Light) -> [u8; 3] {
    match light {
        Light::Ready => [0x22, 0xb0, 0x5a],
        Light::Recording => [0xef, 0x44, 0x44],
        Light::Saving => [0x2f, 0x6b, 0xff],
        Light::Problem => [0xe8, 0xa3, 0x17],
    }
}

pub fn icon_pixels(light: Light, size: u32, light_taskbar: bool) -> Vec<u8> {
    const SAMPLES: u32 = 4;
    let ring: [u8; 3] = if light_taskbar {
        [0x3a, 0x3a, 0x3a]
    } else {
        [0xd8, 0xd8, 0xd8]
    };
    let dot = dot_colour(light);
    let scale = f64::from(size) / 16.0;
    let centre = f64::from(size) / 2.0;
    let outer = 7.5 * scale;
    let inner = outer - 2.0 * scale;
    let dot_radius = 3.0 * scale;
    let mut pixels = vec![0; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let (mut ring_cover, mut dot_cover) = (0_u32, 0_u32);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let dx = f64::from(x) + (f64::from(sx) + 0.5) / f64::from(SAMPLES) - centre;
                    let dy = f64::from(y) + (f64::from(sy) + 0.5) / f64::from(SAMPLES) - centre;
                    let distance = (dx * dx + dy * dy).sqrt();
                    if distance <= outer && distance >= inner {
                        ring_cover += 1;
                    } else if distance <= dot_radius {
                        dot_cover += 1;
                    }
                }
            }
            let cover = ring_cover + dot_cover;
            if cover == 0 {
                continue;
            }
            let at = ((y * size + x) * 4) as usize;
            for channel in 0..3 {
                pixels[at + channel] = ((u32::from(ring[channel]) * ring_cover
                    + u32::from(dot[channel]) * dot_cover)
                    / cover) as u8;
            }
            pixels[at + 3] = (cover * 255 / (SAMPLES * SAMPLES)) as u8;
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tray_state_computed_earlier_but_published_later_never_replaces_a_newer_one() {
        let question = Tray { revision: 5, tooltip: "BattlePlan Recorder\nQuit BattlePlan Recorder?".into(), ..Tray::default() };
        let mut wanted = Tray::default();
        assert!(newer(&mut wanted, question.clone()), "the tray thread publishes the Quit question");
        assert!(!newer(&mut wanted, Tray { revision: 4, ..Tray::default() }), "a worker’s status from before the Quit arrives after it");
        assert_eq!(wanted, question, "and the tray keeps the question");
        let saving = Snapshot { phase: Phase::Waiting, ..Snapshot::default() };
        assert_eq!(tooltip_for(&saving, true), format!("{}\nSaving, Then Quitting", app_update::recorder_name()));
    }

    #[test]
    fn the_menu_offers_start_only_when_permitted_and_stop_with_save_and_discard_only_while_recording() {
        let idle = Tray { can_start: false, ..Tray::default() };
        assert_eq!(menu(&idle), [Entry::Item(Item::Open, true), Entry::Item(Item::Start, false), Entry::Item(Item::Quit, true)]);
        let ready = Tray { can_start: true, ..Tray::default() };
        assert_eq!(menu(&ready)[1], Entry::Item(Item::Start, true));
        let recording = Tray { can_stop: true, ..Tray::default() };
        assert_eq!(menu(&recording)[1], Entry::Stop, "Stop recording opens Save and Discard");
        for item in Item::ALL {
            assert_eq!(Item::from_id(item.id()), Some(item), "every chosen command maps back to its item");
        }
        assert_eq!(Item::from_id(0), None, "a menu closed without a choice chooses nothing");
    }

    #[test]
    fn a_long_tooltip_ends_in_an_ellipsis_within_the_notification_areas_limit() {
        let snapshot = Snapshot {
            phase: Phase::Saved,
            name: Some("Nederland 🇳🇱 ".repeat(20)),
            ..Snapshot::default()
        };
        let text = tooltip(&snapshot);
        assert!(text.encode_utf16().count() <= TOOLTIP_UNITS);
        assert!(text.starts_with(&format!("{}\nSaved · Nederland 🇳🇱", app_update::recorder_name())));
        assert!(text.ends_with('…'));
    }

    #[test]
    fn a_waiting_question_and_recording_lag_come_before_the_name_and_no_instruction_is_added() {
        let name = app_update::recorder_name();
        let asking = Snapshot {
            phase: Phase::Recording,
            name: Some("Nederland 🇳🇱 ".repeat(20)),
            behind: Some(14),
            prompt: Some(crate::panel::Prompt { id: 1, quitting: true, discarding: false, session_key: 1 }),
            problem: Some(crate::fault::Notice::warning("Hours Not Recorded")),
            ..Snapshot::default()
        };
        assert_eq!(tooltip(&asking), format!("{name}\nQuit BattlePlan Recorder?\nRecording Lag 14 Hours"), "the decision first, then the lag; the name stays in the panel");
        let lagging = Snapshot { prompt: None, problem: None, ..asking.clone() };
        assert_eq!(tooltip(&lagging), format!("{name}\nRecording Lag 14 Hours"));
        let troubled = Snapshot { prompt: None, behind: None, ..asking.clone() };
        assert_eq!(tooltip(&troubled), format!("{name}\nHours Not Recorded"), "a problem is named by its title");
        let waiting = Snapshot { name: Some("Nederland".into()), ..Snapshot::default() };
        assert_eq!(tooltip(&waiting), format!("{name}\nWaiting For The Game"));
        for snapshot in [asking, lagging, troubled, waiting] {
            let text = tooltip(&snapshot);
            assert!(text.encode_utf16().count() <= TOOLTIP_UNITS && !text.contains("Click"), "{text}");
        }
    }

}
