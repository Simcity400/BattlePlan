use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, Default)]
pub enum Threads {
    #[default]
    Global,
    Pool(Arc<rayon::ThreadPool>),
    Inline,
}

impl Threads {
    pub fn bounded() -> Self {
        static SHARED: OnceLock<Threads> = OnceLock::new();
        SHARED
            .get_or_init(|| {
                let cores = std::thread::available_parallelism().map(usize::from).unwrap_or(1);
                if cores <= 1 {
                    return Threads::Inline;
                }
                let workers = (cores / 2).clamp(2, 4);
                match rayon::ThreadPoolBuilder::new()
                    .num_threads(workers)
                    .thread_name(|i| format!("recording-{i}"))
                    .build()
                {
                    Ok(pool) => Threads::Pool(Arc::new(pool)),
                    Err(_) => Threads::Global,
                }
            })
            .clone()
    }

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
