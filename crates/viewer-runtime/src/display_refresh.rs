
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

pub const FALLBACK: f64 = 60.0;

const REREAD_MS: u64 = 1_000;

static GIVEN: AtomicU64 = AtomicU64::new(0);
static WINDOWS: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());

pub type Reader = Arc<dyn Fn() -> Option<u32> + Send + Sync>;

struct Following {
    key: usize,
    read: Reader,
    hz: u64,
    at: u64,
}

thread_local! {
    static FOLLOWED: RefCell<Option<Following>> = const { RefCell::new(None) };
    static UNFOLLOWED: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

fn started() -> Instant {
    static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *STARTED.get_or_init(Instant::now)
}

fn windows() -> std::sync::MutexGuard<'static, Vec<(usize, u64)>> {
    WINDOWS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn pace_at(hz: f64) {
    if hz.is_finite() && hz > 0.0 {
        GIVEN.store(hz.to_bits(), Ordering::Release);
    }
}

#[must_use = "the window is followed while this is held"]
pub struct Followed(usize);

impl Drop for Followed {
    fn drop(&mut self) {
        let mut held = windows();
        if let Some(at) = held.iter().position(|&(window, _)| window == self.0) {
            held.swap_remove(at);
        }
        FOLLOWED.with_borrow_mut(|followed| {
            if followed.as_ref().is_some_and(|followed| followed.key == self.0) {
                *followed = None;
            }
        });
    }
}

pub fn follow(read: impl Fn() -> Option<u32> + Send + Sync + 'static) -> Followed {
    let read: Reader = Arc::new(read);
    let key = Arc::as_ptr(&read).cast::<()>() as usize;
    FOLLOWED.set(Some(Following { key, read, hz: 0, at: 0 }));
    windows().push((key, 0));
    Followed(key)
}

pub fn hz() -> Option<f64> {
    limited(shown())
}

fn limited(shown: Option<f64>) -> Option<f64> {
    match (shown, super::frame_limit::limit()) {
        (Some(shown), Some(limit)) => Some(shown.min(limit)),
        (shown, limit) => shown.or(limit),
    }
}

fn shown() -> Option<f64> {
    let given = GIVEN.load(Ordering::Acquire);
    if given != 0 {
        return Some(f64::from_bits(given));
    }
    let now = started().elapsed().as_millis() as u64 + 1;
    let fresh = |at: u64| at != 0 && now.saturating_sub(at) < REREAD_MS;
    let read = followed_hz(now).unwrap_or_else(|| {
        let (hz, at) = UNFOLLOWED.get();
        if fresh(at) {
            return hz;
        }
        let hz = u64::from(content_reader_settings::settings::display_refresh_hz(None).unwrap_or(0));
        UNFOLLOWED.set((hz, now));
        hz
    });
    (read != 0).then_some(read as f64)
}

fn followed_hz(now: u64) -> Option<u64> {
    let fresh = |at: u64| at != 0 && now.saturating_sub(at) < REREAD_MS;
    FOLLOWED.with_borrow_mut(|followed| {
        let followed = followed.as_mut()?;
        if !fresh(followed.at) {
            followed.hz = u64::from((followed.read)().unwrap_or(0));
            followed.at = now;
            if let Some(held) = windows().iter_mut().find(|(held, _)| *held == followed.key) {
                held.1 = followed.hz;
            }
        }
        Some(followed.hz)
    })
}

pub fn rate() -> f64 {
    hz().unwrap_or(FALLBACK)
}

pub fn fastest() -> f64 {
    let given = GIVEN.load(Ordering::Acquire);
    let shown = match given {
        0 => fastest_read(&windows()),
        _ => Some(f64::from_bits(given)),
    };
    match shown {
        Some(shown) => limited(Some(shown)).unwrap_or(shown),
        None => rate(),
    }
}

fn fastest_read(windows: &[(usize, u64)]) -> Option<f64> {
    windows.iter().map(|&(_, read)| read).max().filter(|&read| read != 0).map(|read| read as f64)
}

#[cfg(test)]
mod tests {
    use super::{fastest_read, follow, followed_hz, windows};

    #[test]
    fn the_fastest_open_window_caps_the_simulation_and_a_closed_one_leaves_it() {
        let (followed_main, followed_popout) = (follow(|| None), follow(|| None));
        let (main, popout) = (followed_main.0, followed_popout.0);
        let set = |window: usize, hz: u64| {
            if let Some(held) = windows().iter_mut().find(|(held, _)| *held == window) {
                held.1 = hz;
            }
        };
        let ours = || windows().iter().copied().filter(|&(window, _)| window == main || window == popout).collect::<Vec<_>>();
        set(main, 144);
        set(popout, 60);
        assert_eq!(fastest_read(&ours()), Some(144.0), "the main map's display, not the pop-out's");
        set(popout, 240);
        assert_eq!(fastest_read(&ours()), Some(240.0), "a faster pop-out raises it");
        drop(followed_main);
        assert_eq!(ours().len(), 1, "a closed window is followed no more");
        set(popout, 60);
        assert_eq!(fastest_read(&ours()), Some(60.0), "and the window left caps it");
        drop(followed_popout);
        assert!(ours().is_empty());
    }

    #[test]
    fn a_followed_window_is_paced_by_what_its_reader_says() {
        let followed = follow(|| Some(144));
        assert_eq!(followed_hz(1), Some(144));
        assert!(windows().contains(&(followed.0, 144)), "the reading caps the simulation too");
    }
}
