use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use recording::Generation;

use crate::hours::{Asked, digest};
use crate::pace;

type Hour = (u32, i32);

const LONGEST: Duration = Duration::from_millis(1);

pub struct Drag {
    ask: Sender<Hour>,
    read: Receiver<(Hour, Option<u64>)>,
    shown: Option<(Hour, Option<u64>)>,
}

impl Drag {
    pub fn new(asked: Asked) -> Self {
        let (ask, hours) = channel::<Hour>();
        let (tell, read) = channel();
        std::thread::spawn(move || {
            let (reader, generation) = (asked.open(), Generation::default());
            for at in hours {
                let line = asked.line(&reader, at.0);
                let told = digest(&asked.read(&reader, &line, &generation, at));
                if tell.send((at, told)).is_err() {
                    return;
                }
            }
        });
        Self { ask, read, shown: None }
    }

    pub fn frame(&mut self, at: Hour) {
        pace::start();
        self.ask.send(at).expect("the helper reads");
        while self.shown.is_none_or(|shown| shown.0 != at) {
            pace::wait();
            let read = if pace::settled() || self.shown.is_none() { self.read.recv().ok() } else { self.read.recv_timeout(LONGEST).ok() };
            if read.is_none() {
                pace::timer(LONGEST.as_nanos() as u64);
            }
            pace::mark();
            let Some(read) = read else { break };
            self.shown = Some(read);
        }
        pace::stop();
        let (hour, told) = self.shown.expect("a first picture");
        pace::behind(hour.1.abs_diff(at.1));
        if let Some(told) = told {
            pace::answer(told);
        }
    }
}
