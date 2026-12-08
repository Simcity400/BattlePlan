use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use winit::window::Window as Winit;

pub const NATIVE: bool = cfg!(windows);

pub const CAPTURE_REFUSED: &str = "Windows refused WDA_EXCLUDEFROMCAPTURE for the full-screen controls";

static REFUSAL_LOGGED: AtomicBool = AtomicBool::new(false);

pub fn log_refusal(why: &str) -> bool {
    if REFUSAL_LOGGED.swap(true, Ordering::Relaxed) {
        return false;
    }
    eprintln!("{CAPTURE_REFUSED}: {why}");
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Painted {
    pub origin: [u32; 2],
    pub size: [u32; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    pub surface: [u32; 2],
    pub dirty: Painted,
    pub bgra: Vec<u8>,
}

#[cfg(windows)]
mod native {
    use std::ffi::c_void;

    use windows_sys::Win32::Foundation::{HWND, POINT, RECT, SIZE};
    use windows_sys::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowDisplayAffinity, GetWindowLongPtrW, SetWindowDisplayAffinity, SetWindowLongPtrW, ULW_ALPHA, UPDATELAYEREDWINDOWINFO, UpdateLayeredWindowIndirect, WDA_EXCLUDEFROMCAPTURE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW};

    pub fn exclude_from_capture(hwnd: isize) -> Result<(), String> {
        let hwnd = hwnd as HWND;
        // SAFETY: SetWindowDisplayAffinity only reads the handle; an invalid one makes it fail, which is reported.
        if unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }

    pub fn affinity(hwnd: isize) -> Option<u32> {
        let hwnd = hwnd as HWND;
        let mut held = 0u32;
        // SAFETY: the out pointer is a live local; an invalid handle makes the call fail.
        (unsafe { GetWindowDisplayAffinity(hwnd, &raw mut held) } != 0).then_some(held)
    }

    pub fn layered(hwnd: isize) {
        let hwnd = hwnd as HWND;
        // SAFETY: the handle is a live window of this process; only its extended style changes.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | (WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize);
        }
    }

    pub struct Dib {
        dc: HDC,
        bitmap: HBITMAP,
        old: HGDIOBJ,
        bits: *mut u8,
        pub size: [u32; 2],
    }

    // SAFETY: the DIB is only touched from the event-loop thread that owns the overlay window.
    unsafe impl Send for Dib {}

    impl Dib {
        pub fn new(size: [u32; 2]) -> Result<Self, String> {
            let header = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size[0] as i32,
                biHeight: -(size[1] as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            };
            let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
            let mut bits: *mut c_void = std::ptr::null_mut();
            // SAFETY: the info and out pointer are live locals; failures return null handles, which are checked.
            unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                if dc.is_null() {
                    return Err(std::io::Error::last_os_error().to_string());
                }
                let bitmap = CreateDIBSection(dc, &raw const info, DIB_RGB_COLORS, &raw mut bits, std::ptr::null_mut(), 0);
                if bitmap.is_null() || bits.is_null() {
                    DeleteDC(dc);
                    return Err(std::io::Error::last_os_error().to_string());
                }
                let old = SelectObject(dc, bitmap);
                Ok(Self { dc, bitmap, old, bits: bits.cast(), size })
            }
        }

        pub fn copy(&mut self, dirty: super::Painted, bgra: &[u8]) {
            let stride = self.size[0] as usize * 4;
            let width = (dirty.size[0].min(self.size[0].saturating_sub(dirty.origin[0]))) as usize * 4;
            let rows = dirty.size[1].min(self.size[1].saturating_sub(dirty.origin[1])) as usize;
            for row in 0..rows {
                let from = row * dirty.size[0] as usize * 4;
                let to = (dirty.origin[1] as usize + row) * stride + dirty.origin[0] as usize * 4;
                if let Some(line) = bgra.get(from..from + width) {
                    // SAFETY: `to + width` stays inside the DIB: the row and column are clamped to its size above.
                    unsafe { std::ptr::copy_nonoverlapping(line.as_ptr(), self.bits.add(to), width) };
                }
            }
        }

        pub fn present(&self, hwnd: isize, at: [i32; 2], dirty: super::Painted) -> Result<(), String> {
            let hwnd = hwnd as HWND;
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: u8::MAX, AlphaFormat: AC_SRC_ALPHA as u8 };
            let (origin, size, source) = (POINT { x: at[0], y: at[1] }, SIZE { cx: self.size[0] as i32, cy: self.size[1] as i32 }, POINT { x: 0, y: 0 });
            let rect = RECT { left: dirty.origin[0] as i32, top: dirty.origin[1] as i32, right: (dirty.origin[0] + dirty.size[0]) as i32, bottom: (dirty.origin[1] + dirty.size[1]) as i32 };
            // SAFETY: the screen DC is released before returning; every pointer in the info is a live local.
            unsafe {
                let screen = GetDC(std::ptr::null_mut());
                let info = UPDATELAYEREDWINDOWINFO {
                    cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                    hdcDst: screen,
                    pptDst: &raw const origin,
                    psize: &raw const size,
                    hdcSrc: self.dc,
                    pptSrc: &raw const source,
                    crKey: 0,
                    pblend: &raw const blend,
                    dwFlags: ULW_ALPHA,
                    prcDirty: &raw const rect,
                };
                let done = UpdateLayeredWindowIndirect(hwnd, &raw const info);
                ReleaseDC(std::ptr::null_mut(), screen);
                if done == 0 {
                    return Err(std::io::Error::last_os_error().to_string());
                }
            }
            Ok(())
        }
    }

    impl Drop for Dib {
        fn drop(&mut self) {
            // SAFETY: the DC and bitmap were made by `new` and are released once, after restoring the DC's bitmap.
            unsafe {
                SelectObject(self.dc, self.old);
                DeleteObject(self.bitmap);
                DeleteDC(self.dc);
            }
        }
    }
}

#[cfg(windows)]
pub use native::{affinity, exclude_from_capture};

#[cfg(windows)]
fn hwnd_of(window: &Winit) -> Option<isize> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

pub struct OverlayWindow {
    pub window: Arc<Winit>,
    pub excluded: Result<(), String>,
    at: [i32; 2],
    #[cfg(windows)]
    dib: Option<native::Dib>,
}

impl OverlayWindow {
    pub fn make(event_loop: &winit::event_loop::ActiveEventLoop, owner: &Winit) -> Result<Self, String> {
        let monitor = owner.current_monitor().ok_or("the full-screen window is on no monitor")?;
        let (at, size) = (monitor.position(), monitor.size());
        let attributes = Winit::default_attributes().with_title(crate::map::POPOUT_TITLE).with_decorations(false).with_visible(false).with_resizable(false).with_active(false).with_position(at).with_inner_size(size);
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::WindowAttributesExtWindows;
            let attributes = attributes.with_skip_taskbar(true);
            match hwnd_of(owner) {
                Some(owner) => attributes.with_owner_window(owner),
                None => attributes,
            }
        };
        let window = Arc::new(event_loop.create_window(attributes).map_err(|error| error.to_string())?);
        #[cfg(windows)]
        let excluded = {
            let hwnd = hwnd_of(&window).ok_or("the full-screen controls have no Win32 window")?;
            native::layered(hwnd);
            let excluded = native::exclude_from_capture(hwnd);
            if let Err(why) = &excluded {
                log_refusal(why);
            }
            excluded
        };
        #[cfg(not(windows))]
        let excluded = Err("capture exclusion is a Windows feature".to_owned());
        window.set_visible(true);
        Ok(Self {
            window,
            excluded,
            at: [at.x, at.y],
            #[cfg(windows)]
            dib: None,
        })
    }

    pub fn follow(&mut self, owner: &Winit) {
        let Some(monitor) = owner.current_monitor() else { return };
        let (at, size) = (monitor.position(), monitor.size());
        if self.at != [at.x, at.y] || self.window.inner_size() != size {
            self.at = [at.x, at.y];
            self.window.set_outer_position(at);
            let _ = self.window.request_inner_size(size);
        }
    }

    pub fn paint(&mut self, pixels: &Pixels) -> Result<(), String> {
        #[cfg(windows)]
        {
            let hwnd = hwnd_of(&self.window).ok_or("the full-screen controls have no Win32 window")?;
            if self.dib.as_ref().is_none_or(|dib| dib.size != pixels.surface) {
                self.dib = Some(native::Dib::new(pixels.surface)?);
            }
            let Some(dib) = self.dib.as_mut() else { return Ok(()) };
            dib.copy(pixels.dirty, &pixels.bgra);
            let whole = pixels.dirty.origin == [0, 0] && pixels.dirty.size == pixels.surface;
            let dirty = if self.dib.as_ref().is_some_and(|dib| dib.size == pixels.surface) && !whole { pixels.dirty } else { Painted { origin: [0, 0], size: pixels.surface } };
            self.dib.as_ref().map_or(Ok(()), |dib| dib.present(hwnd, self.at, dirty))
        }
        #[cfg(not(windows))]
        {
            let _ = pixels;
            Ok(())
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn plain_window() -> isize {
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_POPUP};
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a built-in window class with no parent, menu or creation data; the handle is destroyed by the test.
        unsafe { CreateWindowExW(0, class.as_ptr(), std::ptr::null(), WS_POPUP, 0, 0, 64, 64, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null()) as isize }
    }

    #[test]
    fn the_full_screen_controls_window_is_excluded_from_screen_capture_and_a_refusal_is_named_once() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyWindow, WDA_EXCLUDEFROMCAPTURE};
        let hwnd = plain_window();
        assert!(hwnd != 0, "a test window: {}", std::io::Error::last_os_error());
        native::layered(hwnd);
        exclude_from_capture(hwnd).expect("this Windows takes the capture exclusion");
        assert_eq!(affinity(hwnd), Some(WDA_EXCLUDEFROMCAPTURE), "GetWindowDisplayAffinity reads back the exclusion");
        // SAFETY: the handle was made above and is destroyed once.
        unsafe { DestroyWindow(hwnd as _) };
        let refused = exclude_from_capture(0).expect_err("a window that is not there refuses");
        assert!(!refused.is_empty());
        assert!(CAPTURE_REFUSED.contains("WDA_EXCLUDEFROMCAPTURE"), "the refusal names the call");
        let first = log_refusal(&refused);
        assert!(!log_refusal(&refused), "a refusal is logged once per run");
        let _ = first;
    }
}
