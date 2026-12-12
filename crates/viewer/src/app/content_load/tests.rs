use super::{Lane, start};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

const STEPS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Entered(usize),
    Done(usize),
    Stopped(usize),
    Freed,
}

#[derive(Default)]
struct Counts {
    alive: AtomicUsize,
    peak: AtomicUsize,
}

struct Alive {
    load: usize,
    counts: Arc<Counts>,
    seen: mpsc::Sender<(usize, Seen)>,
}

impl Alive {
    fn new(load: usize, counts: &Arc<Counts>, seen: &mpsc::Sender<(usize, Seen)>) -> Self {
        let now = counts.alive.fetch_add(1, Ordering::SeqCst) + 1;
        counts.peak.fetch_max(now, Ordering::SeqCst);
        Self { load, counts: Arc::clone(counts), seen: seen.clone() }
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        self.counts.alive.fetch_sub(1, Ordering::SeqCst);
        let _ = self.seen.send((self.load, Seen::Freed));
    }
}

struct Loaded {
    _alive: Alive,
    steps: Vec<usize>,
}

fn loader(
    load: usize,
    gate: mpsc::Receiver<()>,
    counts: &Arc<Counts>,
    seen: &mpsc::Sender<(usize, Seen)>,
) -> impl FnOnce() -> Result<Loaded, String> + Send + 'static {
    let (counts, seen) = (Arc::clone(counts), seen.clone());
    move || {
        let alive = Alive::new(load, &counts, &seen);
        let mut steps = Vec::new();
        for step in 0..STEPS {
            if let Err(error) = content_reader_layers::stop::check() {
                let _ = seen.send((load, Seen::Stopped(step)));
                return Err(error.to_string());
            }
            let _ = seen.send((load, Seen::Entered(step)));
            gate.recv().map_err(|error| error.to_string())?;
            steps.push(step);
            let _ = seen.send((load, Seen::Done(step)));
        }
        Ok(Loaded { _alive: alive, steps })
    }
}

fn until(seen: &mpsc::Receiver<(usize, Seen)>, log: &mut Vec<(usize, Seen)>, wanted: (usize, Seen)) {
    while !log.contains(&wanted) {
        log.push(seen.recv().expect("a load reports what it does"));
    }
}

fn at(log: &[(usize, Seen)], wanted: (usize, Seen)) -> usize {
    log.iter().position(|event| *event == wanted).unwrap_or_else(|| panic!("{wanted:?} in {log:?}"))
}

fn done(log: &[(usize, Seen)], load: usize) -> usize {
    log.iter().filter(|(of, seen)| *of == load && matches!(seen, Seen::Done(_))).count()
}

#[test]
fn leaving_before_the_map_is_shown_and_coming_back_keeps_one_content_load_alive() {
    static LANE: Lane = Lane::new();
    let counts = Arc::new(Counts::default());
    let (tell, seen) = mpsc::channel();
    let mut log = Vec::new();

    let (open, gate) = mpsc::channel();
    for _ in 0..STEPS {
        open.send(()).expect("the load waits at its gates");
    }
    let alone = start(&LANE, || {}, loader(0, gate, &counts, &tell)).expect("load starts").wait().expect("load ends");
    let uninterrupted = alone.steps.clone();
    drop(alone);
    until(&seen, &mut log, (0, Seen::Freed));
    counts.peak.store(0, Ordering::SeqCst);

    let (open_first, gate) = mpsc::channel();
    let first = start(&LANE, || {}, loader(1, gate, &counts, &tell)).expect("load starts");
    until(&seen, &mut log, (1, Seen::Entered(0)));
    drop(first);
    let (open_second, gate) = mpsc::channel();
    let second = start(&LANE, || {}, loader(2, gate, &counts, &tell)).expect("load starts");
    for _ in 0..STEPS {
        let _ = open_first.send(());
        let _ = open_second.send(());
    }
    let shown = second.wait().expect("the second load ends with the map");
    until(&seen, &mut log, (1, Seen::Freed));
    until(&seen, &mut log, (2, Seen::Entered(0)));

    assert_eq!(done(&log, 1), 1, "the left load finishes only the step in flight: {log:?}");
    assert!(log.contains(&(1, Seen::Stopped(1))), "the left load is told to stop: {log:?}");
    assert!(
        at(&log, (1, Seen::Freed)) < at(&log, (2, Seen::Entered(0))),
        "the left load frees what it held before the next one reads anything: {log:?}"
    );
    assert_eq!(counts.peak.load(Ordering::SeqCst), 1, "content loads alive at once: {log:?}");
    assert_eq!(shown.steps, uninterrupted, "the map comes back as one uninterrupted load makes it");
    drop(shown);
    assert_eq!(counts.alive.load(Ordering::SeqCst), 0);
}

#[test]
fn leaving_and_not_coming_back_frees_what_the_load_held() {
    static LANE: Lane = Lane::new();
    let counts = Arc::new(Counts::default());
    let (tell, seen) = mpsc::channel();
    let mut log = Vec::new();
    let (open, gate) = mpsc::channel();
    let load = start(&LANE, || {}, loader(3, gate, &counts, &tell)).expect("load starts");
    open.send(()).expect("the load waits at its gates");
    until(&seen, &mut log, (3, Seen::Entered(1)));
    drop(load);
    for _ in 0..STEPS {
        let _ = open.send(());
    }
    until(&seen, &mut log, (3, Seen::Freed));
    assert_eq!(done(&log, 3), 2, "the left load finishes only the step in flight: {log:?}");
    assert!(log.contains(&(3, Seen::Stopped(2))), "{log:?}");
    assert_eq!(counts.alive.load(Ordering::SeqCst), 0);
}
