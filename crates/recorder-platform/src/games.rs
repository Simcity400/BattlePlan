use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessState {
    Running,
    Frozen,
    Exiting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameProcess {
    pub pid: u32,
    pub start_time: u64,
    pub state: ProcessState,
}

#[derive(Clone, Copy, Debug)]
pub struct Thread {
    pub state: u32,
    pub wait_reason: u32,
}

const WAITING: u32 = 5;
const SUSPENDED: u32 = 5;
const WR_SUSPENDED: u32 = 12;

pub fn classify(threads: &[Thread], deleting: bool, signalled: bool) -> ProcessState {
    if deleting || signalled {
        ProcessState::Exiting
    } else if threads.iter().all(|thread| {
        thread.state == WAITING && matches!(thread.wait_reason, SUSPENDED | WR_SUSPENDED)
    }) {
        ProcessState::Frozen
    } else {
        ProcessState::Running
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Discovery {
    None,
    One(GameProcess),
    Several(SeveralGames),
}

#[derive(Debug, PartialEq, Eq)]
pub struct SeveralGames(pub Vec<GameProcess>);

pub fn choose_game(found: &[GameProcess]) -> Discovery {
    let mut running = found
        .iter()
        .filter(|game| game.state == ProcessState::Running)
        .copied();
    match (running.next(), running.next()) {
        (None, _) => Discovery::None,
        (Some(one), None) => Discovery::One(one),
        (Some(first), Some(second)) => Discovery::Several(SeveralGames(
            [first, second].into_iter().chain(running).collect(),
        )),
    }
}

fn named(games: &[GameProcess], clock: impl Fn(u64) -> Option<(u16, u16)>) -> String {
    let each: Vec<String> = games
        .iter()
        .map(|game| match clock(game.start_time) {
            Some((hour, minute)) => format!("PID {}, started {hour:02}:{minute:02}", game.pid),
            None => format!("PID {}, start time unknown", game.pid),
        })
        .collect();
    match each.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

impl SeveralGames {
    pub fn text(&self, clock: impl Fn(u64) -> Option<(u16, u16)>) -> String {
        let (count, close) = match self.0.len() {
            2 => ("Two".to_owned(), "Close one"),
            count => (count.to_string(), "Close all but one"),
        };
        format!(
            "{count} games are running: {}. {close} to record.",
            named(&self.0, clock)
        )
    }
}

impl fmt::Display for SeveralGames {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text(crate::windows::local_clock))
    }
}

#[derive(Default)]
pub struct OtherGames(Vec<u32>);

impl OtherGames {
    pub fn notice(
        &mut self,
        chosen: u32,
        found: &[GameProcess],
        clock: impl Fn(u64) -> Option<(u16, u16)>,
    ) -> Option<String> {
        let mut others: Vec<GameProcess> = found
            .iter()
            .filter(|game| game.state == ProcessState::Running && game.pid != chosen)
            .copied()
            .collect();
        others.sort_by_key(|game| game.pid);
        let pids: Vec<u32> = others.iter().map(|game| game.pid).collect();
        if pids == self.0 {
            return None;
        }
        self.0 = pids;
        match others.len() {
            0 => None,
            1 => Some(format!(
                "Another game is running and will not be recorded: {}.",
                named(&others, clock)
            )),
            _ => Some(format!(
                "Other games are running and will not be recorded: {}.",
                named(&others, clock)
            )),
        }
    }
}
