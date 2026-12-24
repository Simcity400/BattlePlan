use raw_window_handle::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
use windows_sys::Win32::{System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging};

pub fn hidden(instance: &wgpu::Instance) -> wgpu::Surface<'static> {
    let dialog = 32_770 as *const u16;
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let none = std::ptr::null_mut();
        let window = WindowsAndMessaging::CreateWindowExW(0, dialog, std::ptr::null(), WindowsAndMessaging::WS_POPUP, 0, 0, 320, 200, none, none, module, std::ptr::null());
        let mut handle = Win32WindowHandle::new(std::num::NonZeroIsize::new(window as isize).expect("a window"));
        handle.hinstance = std::num::NonZeroIsize::new(module as isize);
        instance
            .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
                raw_window_handle: RawWindowHandle::Win32(handle),
            })
            .expect("a surface")
    }
}
