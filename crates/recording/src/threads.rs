use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub enum Threads {
    #[default]
    Global,
    Pool(Arc<rayon::ThreadPool>),
    Inline,
}

impl Threads {
    pub(crate) fn spread(&self, items: usize, inline: usize) -> bool {
        items > inline && !matches!(self, Threads::Inline)
    }

    pub(crate) fn run<R: Send>(&self, work: impl FnOnce() -> R + Send) -> R {
        match self {
            Threads::Pool(pool) => pool.install(work),
            Threads::Global | Threads::Inline => work(),
        }
    }
}

pub fn release_scratch() {
    crate::batch::release_scratch();
}
