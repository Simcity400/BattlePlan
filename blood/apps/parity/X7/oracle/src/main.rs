//! The Rust side of the comparison of unit X7: the window the Rust app opens (winit 0.30.13, egui-winit 0.36.2, arboard
//! 3.6.1, made as crates/app-runtime/src/window.rs makes them), asked and driven as `x7` is, printing the same lines.
#[cfg(windows)]
#[path = "../../recorder-app/src/tray.rs"]
#[allow(dead_code)]
mod tray;
use std::time::Duration;

#[cfg(windows)]
#[path = "../../app-runtime/src/overlay_window.rs"]
#[allow(dead_code)]
mod overlay_window;
mod map {
    pub const POPOUT_TITLE: &str = "BattlePlan Map";
}

/// As much of the recorder as its tray.rs names.
#[cfg(windows)]
mod host {
    use crate::{panel::Area, tray};
    use std::sync::{Mutex, MutexGuard};
    #[derive(Debug)]
    pub enum AppEvent {
        Tray,
        Open { prompted: bool },
        Toggle(Option<Area>, u32),
        Menu(tray::Item),
    }
    pub struct Host(Mutex<tray::Tray>);
    impl Host {
        pub fn send(&self, _: AppEvent) {}
        pub fn tray(&self) -> MutexGuard<'_, tray::Tray> {
            self.0.lock().unwrap()
        }
    }
}
mod panel {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Area {
        pub x: i32,
        pub y: i32,
        pub width: i32,
        pub height: i32,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Prompt {
        pub quitting: bool,
        pub discarding: bool,
    }
}
#[allow(dead_code)]
mod snapshot {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Light {
        Idle,
        Recording,
        Saving,
        Attention,
        RecordingAttention,
        Error,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Phase {
        #[default]
        NoGame,
        WaitingForCampaign,
        Connecting,
        Discarded,
    }
    pub struct Notice {
        pub title: String,
        pub quantity: Option<String>,
    }
    pub enum Top {
        Error(Notice),
        Question(crate::panel::Prompt),
        Waiting,
        Behind(u64),
        UnknownBuild,
        Warning(Notice),
        Phase(Phase),
    }
    #[derive(Default)]
    pub struct Snapshot {
        pub name: Option<String>,
        pub waiting_name: Option<String>,
        pub continued: bool,
    }
    impl Snapshot {
        pub fn top(&self) -> Top {
            Top::Phase(Phase::NoGame)
        }
    }
}
mod words {
    pub fn hours_text(hours: u64) -> String {
        hours.to_string()
    }
    pub fn prompt_title(_: bool, _: bool, _: bool) -> &'static str {
        ""
    }
    pub fn phase_name(_: crate::snapshot::Phase) -> &'static str {
        "Waiting For The Game"
    }
}
mod startup {
    pub(crate) fn light_taskbar() -> bool {
        std::env::var_os("X7_LIGHT").is_some()
    }
}
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Fullscreen, Window, WindowId};

enum Ask {
    Do(&'static str),
    Access(egui_winit::accesskit_winit::WindowEvent),
    Leave,
}

struct Main {
    window: Option<Window>,
    state: Option<egui_winit::State>,
    keys: bool,
    theme: bool,
    popout: bool,
    #[cfg(windows)]
    overlay: Option<(std::sync::Arc<Window>, overlay_window::OverlayWindow)>,
    covers: bool,
    grab: bool,
    hold: bool,
    at: PhysicalPosition<f64>,
    speak: Option<String>,
    proxy: EventLoopProxy<Ask>,
}

#[cfg(windows)]
unsafe extern "C" {
    fn parity_x7_hand(module: *const u16) -> u32;
    fn parity_x7_saver(window: isize) -> i32;
}

fn hwnd(window: &Window) -> isize {
    match window.window_handle().unwrap().as_raw() {
        RawWindowHandle::Win32(handle) => handle.hwnd.get(),
        _ => 0,
    }
}

#[cfg(windows)]
fn facts(hwnd: isize) -> String {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindowVisible, IsZoomed};
    let hwnd = hwnd as _;
    let (mut outer, mut client, mut frame) = (RECT::default(), RECT::default(), RECT::default());
    let mut origin = POINT::default();
    unsafe {
        GetWindowRect(hwnd, &mut outer);
        GetClientRect(hwnd, &mut client);
        ClientToScreen(hwnd, &mut origin);
        DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut frame).cast(), 16);
        format!(
            "window {},{} {}x{} client {},{} {}x{} frame {},{} {}x{} style {:x} {:x} visible {} zoomed {} iconic {}",
            outer.left, outer.top, outer.right - outer.left, outer.bottom - outer.top,
            origin.x, origin.y, client.right, client.bottom,
            frame.left, frame.top, frame.right - frame.left, frame.bottom - frame.top,
            GetWindowLongPtrW(hwnd, GWL_STYLE) as u32, GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
            IsWindowVisible(hwnd), IsZoomed(hwnd), IsIconic(hwnd)
        )
    }
}

fn mods(m: egui::Modifiers) -> String {
    format!("ctrl={} shift={} alt={}", m.ctrl, m.shift, m.alt)
}

/// As `mark_keypad` of the app: the system's word on repeats, and which keys lie in the number block.
fn pad(event: &WindowEvent) -> (bool, bool) {
    use winit::keyboard::{KeyCode as K, PhysicalKey};
    let WindowEvent::KeyboardInput { event: key, .. } = event else { return (false, false) };
    let pad = matches!(key.physical_key, PhysicalKey::Code(K::Numpad0 | K::Numpad1 | K::Numpad2 | K::Numpad3 | K::Numpad4 | K::Numpad5 | K::Numpad6 | K::Numpad7 | K::Numpad8 | K::Numpad9
        | K::NumpadAdd | K::NumpadSubtract | K::NumpadMultiply | K::NumpadDivide | K::NumpadDecimal | K::NumpadEnter));
    (key.repeat, pad)
}

fn shown(event: &egui::Event, (repeat, pad): (bool, bool)) -> Option<String> {
    use egui::Event as E;
    Some(match event {
        E::PointerMoved(at) => format!("moved {:?} {:?}", at.x, at.y),
        E::MouseMoved(by) => format!("pulled {:?} {:?}", by.x, by.y),
        E::PointerGone => "left".into(),
        E::PointerButton { pos, button, pressed, modifiers } => format!("button {button:?} pressed={pressed} {:?} {:?} {}", pos.x, pos.y, mods(*modifiers)),
        E::MouseWheel { unit, delta, modifiers, .. } => format!("wheel {unit:?} {:?} {:?} {}", delta.x, delta.y, mods(*modifiers)),
        E::Key { key, physical_key, pressed, modifiers, .. } => format!("key {} {} pad={pad} pressed={pressed} repeat={repeat} {}", key.name(), physical_key.map_or("none", |key| key.name()), mods(*modifiers)),
        E::ModifiersChanged(m) => format!("mods {}", mods(*m)),
        E::Text(text) => format!("text {text:?}"),
        E::Ime(egui::ImeEvent::Preedit { text, active_range_chars }) => format!("composing {text:?} {active_range_chars:?}"),
        E::Ime(egui::ImeEvent::Commit(text)) => format!("composed {text:?}"),
        E::Cut => "cut".into(),
        E::Copy => "copy".into(),
        E::Paste(text) => format!("paste {text:?}"),
        E::WindowFocused(on) => format!("focused {on}"),
        E::Touch { id, phase, pos, .. } => format!("finger {} {phase:?} {:?} {:?}", id.0, pos.x, pos.y),
        _ => "another".into(),
    })
}

fn role(name: &str) -> egui::accesskit::Role {
    use egui::accesskit::Role as R;
    match name {
        "Unknown" => R::Unknown,
        "Window" => R::Window,
        "Dialog" => R::Dialog,
        "AlertDialog" => R::AlertDialog,
        "Alert" => R::Alert,
        "Group" => R::Group,
        "Pane" => R::Pane,
        "Label" => R::Label,
        "Heading" => R::Heading,
        "Paragraph" => R::Paragraph,
        "Image" => R::Image,
        "Button" => R::Button,
        "CheckBox" => R::CheckBox,
        "RadioButton" => R::RadioButton,
        "RadioGroup" => R::RadioGroup,
        "Switch" => R::Switch,
        "Slider" => R::Slider,
        "SpinButton" => R::SpinButton,
        "ProgressIndicator" => R::ProgressIndicator,
        "Link" => R::Link,
        "TextInput" => R::TextInput,
        "MultilineTextInput" => R::MultilineTextInput,
        "PasswordInput" => R::PasswordInput,
        "ComboBox" => R::ComboBox,
        "ListBox" => R::ListBox,
        "ListBoxOption" => R::ListBoxOption,
        "List" => R::List,
        "ListItem" => R::ListItem,
        "Menu" => R::Menu,
        "MenuItem" => R::MenuItem,
        "MenuItemCheckBox" => R::MenuItemCheckBox,
        "MenuItemRadio" => R::MenuItemRadio,
        "Tab" => R::Tab,
        "TabList" => R::TabList,
        "TabPanel" => R::TabPanel,
        "Table" => R::Table,
        "Row" => R::Row,
        "Cell" => R::Cell,
        "ColumnHeader" => R::ColumnHeader,
        "RowHeader" => R::RowHeader,
        "Toolbar" => R::Toolbar,
        "Tooltip" => R::Tooltip,
        "Status" => R::Status,
        "Canvas" => R::Canvas,
        "Splitter" => R::Splitter,
        "ScrollView" => R::ScrollView,
        "ColorWell" => R::ColorWell,
        "GenericContainer" => R::GenericContainer,
        "TextRun" => R::TextRun,
        _ => R::Unknown,
    }
}

fn action(name: &str) -> egui::accesskit::Action {
    use egui::accesskit::Action as A;
    match name {
        "Click" => A::Click,
        "Focus" => A::Focus,
        "Blur" => A::Blur,
        "Collapse" => A::Collapse,
        "Expand" => A::Expand,
        "Decrement" => A::Decrement,
        "Increment" => A::Increment,
        "ScrollDown" => A::ScrollDown,
        "ScrollLeft" => A::ScrollLeft,
        "ScrollRight" => A::ScrollRight,
        "ScrollUp" => A::ScrollUp,
        "ScrollIntoView" => A::ScrollIntoView,
        "SetValue" => A::SetValue,
        "SetTextSelection" => A::SetTextSelection,
        "ShowContextMenu" => A::ShowContextMenu,
        _ => A::Click,
    }
}

/// The nodes of tree.txt, whose first line says what each column is.
fn tree(text: &str) -> egui::accesskit::TreeUpdate {
    use egui::accesskit::{Live, Node, NodeId, Rect, Toggled, Tree, TreeId, TreeUpdate};
    let mut nodes = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let part: Vec<&str> = line.split('\t').collect();
        let mut node = Node::new(role(part[1]));
        let given = |at: usize| (part[at] != "-").then(|| part[at]);
        if let Some(children) = given(2) {
            node.set_children(children.split(',').map(|id| NodeId(id.parse().unwrap())).collect::<Vec<_>>());
        }
        let edge: Vec<f64> = part[3].split(',').map(|number| number.parse().unwrap()).collect();
        node.set_bounds(Rect { x0: edge[0], y0: edge[1], x1: edge[2], y1: edge[3] });
        given(4).map(|text| node.set_label(text));
        given(5).map(|text| node.set_value(text));
        given(6).map(|text| node.set_description(text));
        for name in given(7).into_iter().flat_map(|names| names.split(',')) {
            node.add_action(action(name));
        }
        given(8).map(|state| node.set_toggled(match state { "Off" => Toggled::False, "On" => Toggled::True, _ => Toggled::Mixed }));
        given(9).map(|on| node.set_selected(on == "true"));
        given(10).map(|on| node.set_expanded(on == "true"));
        if let Some(range) = given(11) {
            let numbers: Vec<Option<f64>> = range.split('/').map(|number| number.parse().ok()).collect();
            numbers[0].map(|n| node.set_numeric_value(n));
            numbers[1].map(|n| node.set_min_numeric_value(n));
            numbers[2].map(|n| node.set_max_numeric_value(n));
            numbers[3].map(|n| node.set_numeric_value_step(n));
        }
        if let Some((place, count)) = given(12).and_then(|text| text.split_once('/')) {
            node.set_position_in_set(place.parse().unwrap());
            node.set_size_of_set(count.parse().unwrap());
        }
        given(13).map(|live| node.set_live(if live == "Polite" { Live::Polite } else { Live::Assertive }));
        match part[14] {
            "disabled" => node.set_disabled(),
            "hidden" => node.set_hidden(),
            "modal" => node.set_modal(),
            _ => {}
        }
        nodes.push((NodeId(part[0].parse().unwrap()), node));
    }
    TreeUpdate { nodes, tree: Some(Tree::new(NodeId(1))), tree_id: TreeId::ROOT, focus: NodeId(1) }
}

impl From<egui_winit::accesskit_winit::Event> for Ask {
    fn from(event: egui_winit::accesskit_winit::Event) -> Self {
        Ask::Access(event.window_event)
    }
}

const STEPS: [&str; 13] = ["open", "show", "resize", "place", "maximise", "restore", "minimise", "to front", "full screen", "window again", "maximise again", "full screen from maximised", "maximised again"];

#[cfg(windows)]
impl Main {
    /// The controls over a full screen, as full_screen of crates/app-runtime/src/window.rs opens them.
    fn cover(&mut self, event_loop: &ActiveEventLoop, attributes: winit::window::WindowAttributes) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, GetWindowLongPtrW};
        let window = std::sync::Arc::new(event_loop.create_window(attributes).unwrap());
        window.set_visible(true);
        window.set_fullscreen(Some(Fullscreen::Borderless(window.current_monitor())));
        let mut overlay = overlay_window::OverlayWindow::make(event_loop, &window).unwrap();
        let size = overlay.window.inner_size();
        let surface = [size.width, size.height];
        let over = hwnd(&overlay.window);
        let facts = |what: &str| println!("{what}: {} owned {} affinity {:?}", facts(over), unsafe { GetWindowLongPtrW(over as _, GWLP_HWNDPARENT) } == hwnd(&window), overlay_window::affinity(over));
        facts("open");
        let whole = overlay_window::Pixels { surface, dirty: overlay_window::Painted { origin: [0, 0], size: surface }, bgra: vec![0; (surface[0] * surface[1] * 4) as usize] };
        println!("whole {:?}", overlay.paint(&whole));
        let part = overlay_window::Pixels { surface, dirty: overlay_window::Painted { origin: [100, 200], size: [64, 32] }, bgra: vec![0x80; 64 * 32 * 4] };
        println!("part {:?}", overlay.paint(&part));
        facts("painted");
        self.overlay = Some((window, overlay));
        event_loop.exit();
    }
}

impl ApplicationHandler<Ask> for Main {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let attributes = Window::default_attributes().with_visible(false).with_decorations(false).with_title("X7").with_inner_size(PhysicalSize::new(640, 400));
        #[cfg(windows)]
        let attributes = if self.popout { attributes } else { winit::platform::windows::WindowAttributesExtWindows::with_undecorated_shadow(attributes, true) };
        #[cfg(windows)]
        if self.covers {
            return self.cover(event_loop, attributes);
        }
        let window = event_loop.create_window(attributes).unwrap();
        if self.theme {
            // As the start of `frames` in crates/app-runtime/src/window.rs.
            println!("dark {}", window.theme().is_none_or(|theme| theme == winit::window::Theme::Dark));
            return event_loop.exit();
        }
        window.set_outer_position(PhysicalPosition::new(100, 80));
        let mut state = egui_winit::State::new(egui::Context::default(), egui::ViewportId::ROOT, event_loop, Some(window.scale_factor() as f32), window.theme(), None);
        let proxy = self.proxy.clone();
        if self.speak.is_some() {
            state.init_accesskit(event_loop, &window, proxy.clone());
        }
        if self.keys {
            window.set_visible(true);
            if std::env::args().nth(2).is_some_and(|with| with == "composing") {
                window.set_ime_allowed(true);
                state.set_allow_ime(true);
            }
            println!("ready");
        } else {
            std::thread::spawn(move || {
                for step in STEPS {
                    std::thread::sleep(Duration::from_millis(400));
                    let _ = proxy.send_event(Ask::Do(step));
                    // linux.py looks at the window and then lets it go on.
                    #[cfg(not(windows))]
                    let _ = std::io::stdin().read_line(&mut String::new());
                }
                std::thread::sleep(Duration::from_millis(400));
                let _ = proxy.send_event(Ask::Leave);
            });
        }
        self.window = Some(window);
        self.state = Some(state);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, ask: Ask) {
        let Some(window) = &self.window else { return };
        if let Ask::Access(event) = &ask {
            use egui_winit::accesskit_winit::WindowEvent as Access;
            match event {
                Access::InitialTreeRequested => {
                    println!("a reader came");
                    let update = tree(self.speak.as_deref().unwrap());
                    self.state.as_mut().unwrap().accesskit.as_mut().unwrap().update_if_active(|| update);
                }
                Access::ActionRequested(request) => println!("asks {:?} of {} {}", request.action, request.target_node.0, request.data.as_ref().map_or("None".into(), |data| format!("{data:?}"))),
                Access::AccessibilityDeactivated => {}
            }
            return;
        }
        #[cfg(windows)]
        println!("{}\ntold full {}, screen saver {}", facts(hwnd(window)), window.fullscreen().is_some(), unsafe { parity_x7_saver(hwnd(window)) });
        match ask {
            Ask::Do(step) => {
                println!("-- {step}");
                match step {
                    "show" => window.set_visible(true),
                    "resize" => drop(window.request_inner_size(PhysicalSize::new(800, 500))),
                    "place" => window.set_outer_position(PhysicalPosition::new(300, 200)),
                    "maximise" | "maximise again" => window.set_maximized(true),
                    "restore" => window.set_maximized(false),
                    "minimise" => window.set_minimized(true),
                    "to front" => {
                        window.set_minimized(false);
                        window.focus_window();
                    }
                    "full screen" | "full screen from maximised" => window.set_fullscreen(Some(Fullscreen::Borderless(window.current_monitor()))),
                    "window again" | "maximised again" => window.set_fullscreen(None),
                    _ => {}
                }
            }
            Ask::Access(_) => {}
            Ask::Leave => event_loop.exit(),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let (true, Some(window)) = (self.hold, &self.window) {
            // As `Main::grab` and the CursorMoved of crates/app-runtime/src/window.rs.
            let size = window.inner_size();
            let middle = PhysicalPosition::new(f64::from(size.width / 2), f64::from(size.height / 2));
            match event {
                WindowEvent::Focused(true) => {
                    window.set_cursor_visible(false);
                    let held = window.set_cursor_grab(winit::window::CursorGrabMode::Confined).is_ok() && window.set_cursor_position(middle).is_ok();
                    println!("held {held}");
                }
                WindowEvent::CursorMoved { position, .. } => {
                    let by = ((position.x - middle.x) as f32, (position.y - middle.y) as f32);
                    if by != (0.0, 0.0) {
                        println!("pulled {:?} {:?}", by.0, by.1);
                        let _ = window.set_cursor_position(middle);
                    }
                }
                WindowEvent::CloseRequested => event_loop.exit(),
                _ => {}
            }
            return;
        }
        if let (true, Some(window)) = (self.grab, &self.window) {
            match event {
                WindowEvent::Resized(size) => println!("size {}x{}", size.width, size.height),
                WindowEvent::CursorMoved { position, .. } => {
                    self.at = position;
                    println!("at {:?} {:?}", position.x as f32, position.y as f32);
                }
                WindowEvent::MouseInput { state: winit::event::ElementState::Pressed, button: winit::event::MouseButton::Left, .. } => {
                    let done = if self.at.x > 500.0 && self.at.y > 300.0 { window.drag_resize_window(winit::window::ResizeDirection::SouthEast) } else { window.drag_window() };
                    if let Err(why) = done {
                        println!("refused Drag: {why}");
                    }
                }
                WindowEvent::CloseRequested => event_loop.exit(),
                _ => {}
            }
            return;
        }
        if !self.keys || self.speak.is_some() {
            if matches!(event, WindowEvent::CloseRequested) {
                event_loop.exit();
            }
            if let (Some(window), Some(state)) = (&self.window, &mut self.state) {
                let _ = state.on_window_event(window, &event);
            }
            return;
        }
        let (Some(window), Some(state)) = (&self.window, &mut self.state) else { return };
        match &event {
            WindowEvent::CloseRequested => {
                println!("close");
                return event_loop.exit();
            }
            WindowEvent::DroppedFile(path) => println!("dropped {}", path.display()),
            WindowEvent::KeyboardInput { event: key, .. } if key.logical_key == winit::keyboard::NamedKey::ContextMenu => return println!("menu pressed={}", key.state.is_pressed()),
            _ => {}
        }
        let marks = pad(&event);
        let _ = state.on_window_event(window, &event);
        for event in std::mem::take(&mut state.egui_input_mut().events) {
            if let Some(line) = shown(&event, marks) {
                println!("{line}");
            }
        }
    }
}

/// The icon goes up, changes twice and says something; what is done to it is printed.
#[cfg(windows)]
fn icon() {
    use snapshot::Light;
    use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, TranslateMessage};
    let send = |event: host::AppEvent| {
        println!("{event:?}");
        if matches!(event, host::AppEvent::Menu(tray::Item::Quit)) {
            std::process::exit(0);
        }
    };
    let icon = tray::NotifyIcon::create(Box::new(send)).unwrap();
    icon.follow(&tray::Tray { revision: 1, light: Light::Recording, tooltip: "BattlePlan Recorder (Test)\nRecording \u{b7} Österreich \u{1f600}".into(), can_start: false, can_stop: true, saving: false });
    icon.follow(&tray::Tray { revision: 2, light: Light::Recording, tooltip: "x".repeat(200), can_start: false, can_stop: true, saving: false });
    icon.follow(&tray::Tray { revision: 3, light: Light::Error, tooltip: "x".repeat(200), can_start: false, can_stop: true, saving: false });
    icon.notify(&"Hours were not recorded. ".repeat(20));
    println!("ready");
    let mut message = MSG::default();
    unsafe {
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// The icons themselves, for the Blood side to show: the drawing of them is the recorder's own work.
#[cfg(windows)]
fn icons(folder: &str) {
    use snapshot::Light;
    for (name, light) in [("idle", Light::Idle), ("recording", Light::Recording), ("error", Light::Error)] {
        std::fs::write(format!("{folder}/{name}.rgba"), tray::icon_pixels(light, 32, false)).unwrap();
    }
}

#[cfg(windows)]
mod settings {
    use std::{ffi::{OsStr, c_void}, os::windows::ffi::OsStrExt};
    use windows_sys::Win32::{Foundation::ERROR_SUCCESS, System::Registry::*};
    include!(concat!(env!("OUT_DIR"), "/settings.rs"));

    pub fn system(path: &str, hive: &str) {
        let mut settings: HKEY = std::ptr::null_mut();
        unsafe {
            assert_eq!(RegLoadAppKeyW(wide(OsStr::new(hive)).as_ptr(), &mut settings, KEY_ALL_ACCESS, REG_PROCESS_APPKEY as u32, 0), 0);
            assert_eq!(RegOverridePredefKey(HKEY_CURRENT_USER, settings), 0);
        }
        let (key, theme) = (wide(OsStr::new(INTERNET_SETTINGS)), wide(OsStr::new(PERSONALIZE_KEY)));
        for line in std::fs::read_to_string(path).unwrap().split('\n') {
            let parts: Vec<&str> = line.split('\t').collect();
            let (key, names): (_, &[&str]) = match parts.len() {
                2 => (&theme, &["", "SystemUsesLightTheme"]),
                4 => (&key, &["ProxyEnable", "ProxyServer", "ProxyOverride"]),
                _ => continue,
            };
            for (name, value) in names.iter().zip(&parts).filter(|(name, _)| !name.is_empty()) {
                let name = wide(OsStr::new(name));
                unsafe {
                    if *value == "-" {
                        RegDeleteKeyValueW(settings, key.as_ptr(), name.as_ptr());
                    } else if let Some(number) = value.strip_prefix('#') {
                        let number: u32 = number.parse().unwrap();
                        RegSetKeyValueW(settings, key.as_ptr(), name.as_ptr(), REG_DWORD, (&raw const number).cast(), 4);
                    } else {
                        let text = wide(OsStr::new(value));
                        RegSetKeyValueW(settings, key.as_ptr(), name.as_ptr(), REG_SZ, text.as_ptr().cast(), (text.len() * 2) as u32);
                    }
                }
            }
            if parts.len() == 2 {
                println!("light taskbar {}", light_taskbar());
            } else {
                super::show(system_proxy(), parts[3]);
            }
        }
    }
}

fn show(proxy: Option<ureq::Proxy>, host: &str) {
    match proxy {
        Some(proxy) => println!(
            "{:?} {} {} {} {} {}",
            proxy.protocol(), proxy.host(), proxy.port(), proxy.username().unwrap_or("(none)"), proxy.password().unwrap_or("(none)"),
            format!("https://{host}/").parse().is_ok_and(|uri| proxy.is_no_proxy(&uri))
        ),
        None => println!("none"),
    }
}

/// As `x7 proxies`.
fn proxies(path: &str) {
    const NAMES: [&str; 4] = ["ALL_PROXY", "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY"];
    for line in std::fs::read_to_string(path).unwrap().split('\n') {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() != 5 {
            continue;
        }
        for (name, given) in NAMES.iter().zip(&parts) {
            // SAFETY: this program has one thread here.
            unsafe { if *given == "-" { std::env::remove_var(name) } else { std::env::set_var(name, given) } }
        }
        show(ureq::Proxy::try_from_env(), parts[4]);
    }
}

fn main() {
    let what = std::env::args().nth(1).unwrap_or_default();
    #[cfg(windows)]
    if what == "pick" {
        // As pick_file, pick_save and pick_folder of crates/app-details/src/io.rs.
        let given: Vec<String> = std::env::args().skip(2).collect();
        let dialog = rfd::FileDialog::new().set_title(&given[1]);
        let picked = match given[0].as_str() {
            "file" => dialog.add_filter(&given[2], &[&given[2]]).pick_file(),
            "any" => dialog.pick_file(),
            "save" => dialog.set_file_name(&given[3]).add_filter(given[2].to_uppercase(), &[&given[2]]).save_file(),
            _ => dialog.set_directory(&given[2]).pick_folder(),
        };
        return println!("{}", picked.map_or("nothing".into(), |path| path.display().to_string()));
    }
    #[cfg(windows)]
    if what == "alert" {
        // As alert of crates/app-base/src/console.rs.
        let given: Vec<String> = std::env::args().skip(2).collect();
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(&given[0]).set_description(&given[1]).set_buttons(rfd::MessageButtons::Ok).show();
        return;
    }
    #[cfg(windows)]
    if what == "tray" {
        return icon();
    }
    #[cfg(windows)]
    if what == "icons" {
        return icons(&std::env::args().nth(2).unwrap());
    }
    if what == "copy" {
        let path = std::path::PathBuf::from(std::env::args().nth(2).unwrap());
        #[cfg(target_os = "linux")]
        {
            use arboard::SetExtLinux;
            arboard::Clipboard::new().unwrap().set().wait_until(std::time::Instant::now() + Duration::from_secs(4)).file_list(&[path]).unwrap();
        }
        #[cfg(not(target_os = "linux"))]
        arboard::Clipboard::new().unwrap().set().file_list(&[path]).unwrap();
        return;
    }
    #[cfg(windows)]
    if what == "system" {
        return settings::system(&std::env::args().nth(2).unwrap(), &std::env::args().nth(3).unwrap());
    }
    if what == "proxies" {
        return proxies(&std::env::args().nth(2).unwrap());
    }
    if what == "through" {
        // As the client of crates/app-update/src/http.rs, but over plain HTTP: ureq asks a proxy for that the same way.
        let agent = ureq::Agent::config_builder().http_status_as_error(false).proxy(ureq::Proxy::try_from_env()).build().new_agent();
        for address in std::env::args().skip(2) {
            println!("{}", agent.get(&address).call().map_or("unreachable".into(), |answer| format!("status {}", answer.status().as_u16())));
        }
        return;
    }
    if what == "names" {
        for key in egui::Key::ALL {
            println!("{} {} {}", *key as u32, key.name(), key.symbol_or_name());
        }
        return;
    }
    #[cfg(windows)]
    if what == "keys" && std::env::args().nth(2).is_some() || what == "shapes" || what == "popout" {
        assert_eq!(unsafe { parity_x7_hand(std::ptr::null()) }, 6);
    }
    let event_loop = EventLoop::<Ask>::with_user_event().build().unwrap();
    let mut main = Main { window: None, state: None, keys: what == "keys" || what == "speak" || what == "grab" || what == "hold", theme: what == "theme", popout: what == "popout", #[cfg(windows)] overlay: None, covers: what == "overlay", grab: what == "grab", hold: what == "hold", at: PhysicalPosition::new(0.0, 0.0), speak: (what == "speak").then(|| std::fs::read_to_string(std::env::args().nth(2).unwrap()).unwrap()), proxy: event_loop.create_proxy() };
    event_loop.run_app(&mut main).unwrap();
}
