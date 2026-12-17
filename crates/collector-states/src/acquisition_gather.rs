use engine_native_memory::walk::Outcome;

pub struct Request<B> {
    pub base: usize,
    pub game_state: usize,
    pub payload: B,
}

#[derive(Clone, Copy)]
pub struct Report {
    pub result: Outcome,
}

impl Default for Report {
    fn default() -> Self {
        Self {
            result: Outcome::Unavailable {
                reason: "gather acquisition did not complete",
            },
        }
    }
}

impl<B: Default> Request<B> {
    pub fn take(base: usize, game_state: usize, payload: &mut B) -> Self {
        Self {
            base,
            game_state,
            payload: std::mem::take(payload),
        }
    }
}

impl<B> Request<B> {
    pub fn restore(self, payload: &mut B) {
        *payload = self.payload;
    }

    pub fn run(&mut self, walk: impl FnOnce(&mut B) -> Outcome) -> Report {
        Report {
            result: walk(&mut self.payload),
        }
    }
}
