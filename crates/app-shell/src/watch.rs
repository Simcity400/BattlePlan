use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use crate::pool::off_frame;

pub struct Watcher {
    pub folder: PathBuf,
    changes: Receiver<()>,
    stop: Option<os::Stop>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watcher {
    pub fn changed(&self) -> bool {
        self.changes.try_iter().count() > 0
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.stop();
        }
        drop(self.thread.take());
    }
}

pub fn watch(folder: &Path, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Watcher, String> {
    off_frame();
    let (sent, changes) = mpsc::channel();
    let (stop, thread) = os::start(folder, sent, wake).map_err(|error| format!("Couldn’t watch the recordings folder for changes: {error}"))?;
    Ok(Watcher { folder: folder.to_owned(), changes, stop: Some(stop), thread: Some(thread) })
}

#[cfg(windows)]
mod os {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::mpsc::Sender;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW,
        FindNextChangeNotification,
    };
    use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};

    struct Handles {
        change: HANDLE,
        stop: HANDLE,
    }

    // SAFETY: both are kernel handles, which any thread may wait on or signal.
    unsafe impl Send for Handles {}
    // SAFETY: as above; the handles are only waited on, signalled and closed.
    unsafe impl Sync for Handles {}

    pub struct Stop(std::sync::Arc<Handles>);

    impl Stop {
        pub fn stop(self) {
            // SAFETY: the event handle is open until the watcher thread has ended and the last Arc is dropped.
            unsafe { SetEvent(self.0.stop) };
        }
    }

    impl Drop for Handles {
        fn drop(&mut self) {
            // SAFETY: each handle was opened by `start` and is closed exactly once, here.
            unsafe {
                FindCloseChangeNotification(self.change);
                CloseHandle(self.stop);
            }
        }
    }

    pub fn start(folder: &Path, sent: Sender<()>, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<(Stop, std::thread::JoinHandle<()>)> {
        let wide: Vec<u16> = folder.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
        // SAFETY: `wide` is a NUL-terminated wide string that outlives the call.
        let change = unsafe { FindFirstChangeNotificationW(wide.as_ptr(), 1, filter) };
        if change == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: a manual-reset, unsignalled, unnamed event with default security.
        let stop = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if stop.is_null() {
            let error = std::io::Error::last_os_error();
            // SAFETY: `change` was opened above and is not used again.
            unsafe { FindCloseChangeNotification(change) };
            return Err(error);
        }
        let handles = Arc::new(Handles { change, stop });
        let held = Arc::clone(&handles);
        let thread = std::thread::Builder::new().name("recordings folder watcher".into()).spawn(move || {
            let waited = [held.change, held.stop];
            loop {
                // SAFETY: both handles stay open while `held` is alive, which outlives this loop.
                let woke = unsafe { WaitForMultipleObjects(2, waited.as_ptr(), 0, INFINITE) };
                if woke != WAIT_OBJECT_0 {
                    return;
                }
                if sent.send(()).is_err() {
                    return;
                }
                wake();
                // SAFETY: `change` is the open notification handle this loop waits on.
                if unsafe { FindNextChangeNotification(held.change) } == 0 {
                    return;
                }
            }
        })?;
        Ok((Stop(handles), thread))
    }
}

#[cfg(target_os = "linux")]
mod os {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::mpsc::Sender;

    pub struct Stop(libc::c_int);

    impl Stop {
        pub fn stop(self) {
            let one: u64 = 1;
            // SAFETY: the eventfd is open until the watcher thread closes it after seeing this write.
            unsafe { libc::write(self.0, (&raw const one).cast(), std::mem::size_of::<u64>()) };
        }
    }

    fn folders(root: &Path) -> Vec<std::path::PathBuf> {
        let mut out = vec![root.to_owned()];
        let mut at = 0;
        while at < out.len() {
            if let Ok(entries) = std::fs::read_dir(&out[at]) {
                out.extend(entries.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).map(|entry| entry.path()));
            }
            at += 1;
        }
        out
    }

    pub fn start(folder: &Path, sent: Sender<()>, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<(Stop, std::thread::JoinHandle<()>)> {
        // SAFETY: plain system calls with valid flags; failures are reported through errno.
        let (notify, stop) = unsafe { (libc::inotify_init1(libc::IN_CLOEXEC), libc::eventfd(0, libc::EFD_CLOEXEC)) };
        if notify < 0 || stop < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mask = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE;
        for path in folders(folder) {
            let Ok(name) = CString::new(path.as_os_str().as_bytes()) else { continue };
            // SAFETY: `name` is a NUL-terminated path that outlives the call.
            unsafe { libc::inotify_add_watch(notify, name.as_ptr(), mask) };
        }
        let thread = std::thread::Builder::new().name("recordings folder watcher".into()).spawn(move || {
            let mut buffer = [0u8; 4096];
            loop {
                let mut polled = [libc::pollfd { fd: notify, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: stop, events: libc::POLLIN, revents: 0 }];
                // SAFETY: `polled` is a valid array of two pollfd for the whole call.
                let ready = unsafe { libc::poll(polled.as_mut_ptr(), 2, -1) };
                if ready < 0 || polled[1].revents != 0 {
                    break;
                }
                // SAFETY: `buffer` is writable for its whole length.
                let read = unsafe { libc::read(notify, buffer.as_mut_ptr().cast(), buffer.len()) };
                if read <= 0 || sent.send(()).is_err() {
                    break;
                }
                wake();
            }
            // SAFETY: both descriptors were opened by `start` and are closed once, here.
            unsafe {
                libc::close(notify);
                libc::close(stop);
            }
        })?;
        Ok((Stop(stop), thread))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc;

    use super::Watcher;

    #[test]
    fn changing_folder_returns_while_the_old_watcher_is_stopping() {
        let (release, gate) = mpsc::channel::<()>();
        let (finished, ended) = mpsc::channel::<bool>();
        let thread = std::thread::spawn(move || {
            let released = gate.recv_timeout(std::time::Duration::from_secs(5)).is_ok();
            let _ = finished.send(released);
        });
        let (_, changes) = mpsc::channel();
        let watcher = Watcher { folder: PathBuf::new(), changes, stop: None, thread: Some(thread) };
        drop(watcher);
        release.send(()).unwrap();
        assert!(ended.recv().unwrap(), "dropping the old watcher returned before its thread ended");
    }

    #[test]
    fn a_new_file_in_the_watched_folder_is_reported() {
        let folder = std::env::temp_dir().join(format!("battleplan-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("nested")).unwrap();
        let watcher = super::watch(&folder, std::sync::Arc::new(|| {})).unwrap();
        std::fs::write(folder.join("nested").join("new.battleplan"), b"x").unwrap();
        watcher.changes.recv().unwrap();
        drop(watcher);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
