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

pub fn hidden(instance: &wgpu::Instance) -> Result<wgpu::Surface<'static>, String> {
    let dialog = 32_770 as *const u16;
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let none = std::ptr::null_mut();
        let window = WindowsAndMessaging::CreateWindowExW(0, dialog, std::ptr::null(), WindowsAndMessaging::WS_POPUP, 0, 0, 320, 200, none, none, module, std::ptr::null());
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
