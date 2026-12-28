use raw_window_handle::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
use windows_sys::Win32::{System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging};

static WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

fn window() -> *mut std::ffi::c_void {
    WINDOW.load(std::sync::atomic::Ordering::Relaxed) as _
}

pub fn resize(width: i32, height: i32) {
    let only_size = WindowsAndMessaging::SWP_NOMOVE | WindowsAndMessaging::SWP_NOZORDER | WindowsAndMessaging::SWP_NOACTIVATE;
    unsafe { WindowsAndMessaging::SetWindowPos(window(), std::ptr::null_mut(), 0, 0, width, height, only_size) };
}

pub fn close() {
    unsafe { WindowsAndMessaging::DestroyWindow(window()) };
}

#[link(name = "gdi32")]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetDC(window: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn ReleaseDC(window: *mut std::ffi::c_void, screen: *mut std::ffi::c_void) -> i32;
    fn CreateCompatibleDC(like: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn DeleteDC(place: *mut std::ffi::c_void) -> i32;
    fn CreateCompatibleBitmap(like: *mut std::ffi::c_void, width: i32, height: i32) -> *mut std::ffi::c_void;
    fn DeleteObject(picture: *mut std::ffi::c_void) -> i32;
    fn SelectObject(place: *mut std::ffi::c_void, picture: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn PrintWindow(window: *mut std::ffi::c_void, place: *mut std::ffi::c_void, flags: u32) -> i32;
    fn GetPixel(place: *mut std::ffi::c_void, x: i32, y: i32) -> u32;
}

pub fn middle() -> String {
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let (place, picture) = (CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, 320, 200));
        let before = SelectObject(place, picture);
        PrintWindow(window(), place, 2);
        let read = GetPixel(place, 160, 100);
        SelectObject(place, before);
        DeleteObject(picture);
        DeleteDC(place);
        ReleaseDC(std::ptr::null_mut(), screen);
        format!("{:02x}{:02x}{:02x}", read & 0xff, read >> 8 & 0xff, read >> 16 & 0xff)
    }
}

pub fn hidden(instance: &wgpu::Instance) -> Result<wgpu::Surface<'static>, String> {
    opened(instance, 0, WindowsAndMessaging::WS_POPUP, 0)
}

pub fn far_out(instance: &wgpu::Instance) -> Result<wgpu::Surface<'static>, String> {
    let quietly = WindowsAndMessaging::WS_EX_NOACTIVATE | WindowsAndMessaging::WS_EX_TOOLWINDOW;
    opened(instance, quietly, WindowsAndMessaging::WS_POPUP | WindowsAndMessaging::WS_VISIBLE, -20_000)
}

fn opened(instance: &wgpu::Instance, extended: u32, style: u32, at: i32) -> Result<wgpu::Surface<'static>, String> {
    let dialog = 32_770 as *const u16;
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let none = std::ptr::null_mut();
        let window = WindowsAndMessaging::CreateWindowExW(extended, dialog, std::ptr::null(), style, at, at, 320, 200, none, none, module, std::ptr::null());
        WINDOW.store(window as isize, std::sync::atomic::Ordering::Relaxed);
        let mut handle = Win32WindowHandle::new(std::num::NonZeroIsize::new(window as isize).expect("a window"));
        handle.hinstance = std::num::NonZeroIsize::new(module as isize);
        instance
            .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
                raw_window_handle: RawWindowHandle::Win32(handle),
            })
            .map_err(|error| error.to_string())
    }
}
