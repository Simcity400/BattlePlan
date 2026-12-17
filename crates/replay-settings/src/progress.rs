use std::{cell::RefCell, marker::PhantomData, rc::Rc, sync::Arc};

thread_local! {
    static CURRENT: RefCell<Option<Progress>> = const { RefCell::new(None) };
}

#[derive(Clone)]
pub struct Progress(Arc<dyn Fn() + Send + Sync>);

pub struct Guard {
    previous: Option<Progress>,
    _thread: PhantomData<Rc<()>>,
}

impl Progress {
    pub fn new(completed: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(completed))
    }

    pub fn install(self) -> Guard {
        Guard {
            previous: CURRENT.with_borrow_mut(|slot| slot.replace(self)),
            _thread: PhantomData,
        }
    }

    pub fn current() -> Option<Self> {
        CURRENT
            .with_borrow(Clone::clone)
            .or_else(crate::packing::progress)
    }

    pub fn completed() {
        crate::packing::wait_here();
        if let Some(progress) = Self::current() {
            (progress.0)();
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        CURRENT.with_borrow_mut(|slot| *slot = self.previous.take());
    }
}
