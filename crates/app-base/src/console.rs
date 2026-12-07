#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
}

pub fn show(stream: Stream, text: &str) {
    if reaches(stream) || attach() {
        match stream {
            Stream::Out => println!("{text}"),
            Stream::Err => eprintln!("{text}"),
        }
    } else {
        alert(text);
    }
}

pub fn alert(text: &str) {
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(crate::ui_types::app_name()).set_description(text).set_buttons(rfd::MessageButtons::Ok).show();
}

#[cfg(windows)]
mod windows {
    use std::os::windows::io::IntoRawHandle;

    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_CHAR, FILE_TYPE_DISK, FILE_TYPE_PIPE, GetFileType};
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};

    const STREAMS: [STD_HANDLE; 3] = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];

    fn handle(stream: STD_HANDLE) -> HANDLE {
        // SAFETY: GetStdHandle only reads this process's standard handle table.
        unsafe { GetStdHandle(stream) }
    }

    fn missing(handle: HANDLE) -> bool {
        handle.is_null() || handle == INVALID_HANDLE_VALUE
    }

    pub fn reaches(stream: super::Stream) -> bool {
        let handle = handle(match stream {
            super::Stream::Out => STD_OUTPUT_HANDLE,
            super::Stream::Err => STD_ERROR_HANDLE,
        });
        if missing(handle) {
            return false;
        }
        let mut mode = 0;
        // SAFETY: the handle is this process's own standard handle, and both calls only query it.
        unsafe {
            match GetFileType(handle) {
                FILE_TYPE_PIPE | FILE_TYPE_DISK => true,
                FILE_TYPE_CHAR => GetConsoleMode(handle, &raw mut mode) != 0,
                _ => false,
            }
        }
    }

    static ATTACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

    pub fn attach() -> bool {
        *ATTACHED.get_or_init(attach_once)
    }

    fn attach_once() -> bool {
        if STREAMS.into_iter().all(|stream| !missing(handle(stream))) && reaches(super::Stream::Out) && reaches(super::Stream::Err) {
            return false;
        }
        // SAFETY: attaching to the parent's console changes only this process's console, which a GUI-subsystem process does not have.
        if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
            return false;
        }
        for stream in STREAMS {
            if !missing(handle(stream)) {
                continue;
            }
            let name = if stream == STD_INPUT_HANDLE { "CONIN$" } else { "CONOUT$" };
            if let Ok(console) = std::fs::OpenOptions::new().read(true).write(true).open(name) {
                // SAFETY: the handle is a freshly opened console handle given to the standard handle table for the rest of the process.
                unsafe { SetStdHandle(stream, console.into_raw_handle()) };
            }
        }
        true
    }
}

#[cfg(windows)]
pub use windows::{attach, reaches};

#[cfg(not(windows))]
pub fn attach() -> bool {
    false
}

#[cfg(not(windows))]
pub fn reaches(_: Stream) -> bool {
    true
}
