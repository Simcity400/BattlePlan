use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    Intake,
    Chrome,
    Panes,
    Map,
    Dashboard,
    Update,
    Details,
    Draw,
}

impl Pass {
    pub const ALL: [Pass; 8] = [Pass::Intake, Pass::Chrome, Pass::Panes, Pass::Map, Pass::Dashboard, Pass::Update, Pass::Details, Pass::Draw];

    pub fn name(self) -> &'static str {
        match self {
            Pass::Intake => "intake",
            Pass::Chrome => "chrome",
            Pass::Panes => "panes",
            Pass::Map => "map",
            Pass::Dashboard => "dashboard",
            Pass::Update => "update",
            Pass::Details => "details",
            Pass::Draw => "draw",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Passes {
    cpu_ns: [u64; Pass::ALL.len()],
    answer_wait: Option<Duration>,
    began: u64,
    since: u64,
    reads: u32,
}

impl Passes {
    pub fn begin(&mut self) {
        let now = platform::meter::precise_thread_ns();
        *self = Self { began: now, since: now, reads: 1, ..Self::default() };
    }

    pub fn end(&mut self, pass: Pass) {
        let now = platform::meter::precise_thread_ns();
        self.cpu_ns[pass as usize] += now.saturating_sub(self.since);
        self.since = now;
        self.reads += 1;
    }

    pub fn waited(&mut self, wall: Duration) {
        self.answer_wait = Some(self.answer_wait.unwrap_or_default() + wall);
    }

    pub fn cpu_ns(&self, pass: Pass) -> u64 {
        self.cpu_ns[pass as usize]
    }

    pub(crate) fn frame_ns(&self) -> u64 {
        self.since.saturating_sub(self.began)
    }

    pub(crate) fn answer_wait(&self) -> Option<Duration> {
        self.answer_wait
    }

    pub fn reads(&self) -> u32 {
        self.reads
    }
}
