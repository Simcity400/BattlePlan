use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub struct Frames {
    started: AtomicU64,
    published: AtomicU64,
}

pub struct Capture<'a> {
    frames: &'a Frames,
    sequence: u64,
}

impl Frames {
    /// # Safety
    /// Start a fence only in the frame pool's serialized admitted capture. Publish in sequence
    /// order and keep the pool alive through the capture guard's drop.
    pub unsafe fn capture(&self) -> Capture<'_> {
        Capture {
            frames: self,
            sequence: self.started.fetch_add(1, Ordering::SeqCst) + 1,
        }
    }

    pub fn snapshot(&self) -> u64 {
        self.started.load(Ordering::SeqCst)
    }

    /// # Safety
    /// Use a fence sampled from this session and supply every occupied slot from the same pool,
    /// including slots published before the fence completed.
    pub unsafe fn pending<'a>(
        &self,
        fence: u64,
        owned: impl IntoIterator<Item = &'a AtomicU64>,
    ) -> bool {
        self.published.load(Ordering::Acquire) < fence
            || owned.into_iter().any(|owned| {
                let sequence = owned.load(Ordering::Acquire);
                sequence != 0 && sequence <= fence
            })
    }

    /// # Safety
    /// Only the owner of this pool slot may retire its fence, once the spool has settled the frame
    /// or the capture has been refused.
    pub unsafe fn recycle(&self, owned: &AtomicU64) {
        owned.store(0, Ordering::Release);
    }
}

impl Capture<'_> {
    /// # Safety
    /// Publish only the installed slot owned by this capture. Keep the slot in the pool until it is
    /// recycled by its next owner.
    pub unsafe fn frame(&self, owned: &AtomicU64) {
        owned.store(self.sequence, Ordering::Release);
    }
}

impl Drop for Capture<'_> {
    fn drop(&mut self) {
        self.frames
            .published
            .store(self.sequence, Ordering::Release);
    }
}
