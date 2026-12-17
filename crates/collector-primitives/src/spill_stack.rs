use engine_allocation as allocation;
use std::{
    io,
    ops::{Deref, DerefMut},
    ptr,
    sync::atomic::{AtomicPtr, AtomicUsize, Ordering},
};

struct Node<T> {
    next: *mut Node<T>,
    value: T,
}

pub struct SpillStack<T> {
    head: AtomicPtr<Node<T>>,
    len: AtomicUsize,
}

unsafe impl<T: Send> Send for SpillStack<T> {}
unsafe impl<T: Send> Sync for SpillStack<T> {}

impl<T> Default for SpillStack<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> SpillStack<T> {
    pub const fn new() -> Self {
        Self {
            head: AtomicPtr::new(ptr::null_mut()),
            len: AtomicUsize::new(0),
        }
    }

    pub const fn node_size() -> usize {
        size_of::<Node<T>>()
    }

    pub fn push(&self, value: T) -> io::Result<()> {
        self.reserve(value).map(Reserved::push)
    }

    pub fn reserve(&self, value: T) -> io::Result<Reserved<'_, T>> {
        let node = allocation::advisory(|| {
            allocation::boxed(Node {
                next: ptr::null_mut(),
                value,
            })
        })?;
        Ok(Reserved { stack: self, node })
    }

    fn link(&self, node: *mut Node<T>) {
        self.len.fetch_add(1, Ordering::AcqRel);
        let mut head = self.head.load(Ordering::Relaxed);
        loop {
            unsafe { (*node).next = head };
            match self
                .head
                .compare_exchange_weak(head, node, Ordering::Release, Ordering::Relaxed)
            {
                Ok(_) => return,
                Err(current) => head = current,
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.head.load(Ordering::Acquire).is_null()
    }

    pub fn len(&self) -> usize {
        self.len.load(Ordering::Acquire)
    }

    pub fn take(&self) -> Taken<T> {
        let mut node = self.head.swap(ptr::null_mut(), Ordering::Acquire);
        let mut oldest = ptr::null_mut();
        let mut len = 0;
        while !node.is_null() {
            let next = unsafe { (*node).next };
            unsafe { (*node).next = oldest };
            oldest = node;
            node = next;
            len += 1;
        }
        if len != 0 {
            self.len.fetch_sub(len, Ordering::AcqRel);
        }
        Taken { head: oldest, len }
    }

    pub fn take_into(&self, held: &mut Vec<T>) -> Result<(), Taken<T>> {
        let taken = self.take();
        if taken.len == 0 {
            return Ok(());
        }
        if allocation::reserve(held, taken.len).is_err() {
            return Err(taken);
        }
        held.extend(taken);
        Ok(())
    }
}

impl<T> Drop for SpillStack<T> {
    fn drop(&mut self) {
        drop(self.take());
    }
}

pub struct Reserved<'a, T> {
    stack: &'a SpillStack<T>,
    node: Box<Node<T>>,
}

impl<T> Reserved<'_, T> {
    pub fn push(self) {
        let Self { stack, node } = self;
        stack.link(Box::into_raw(node));
    }
}

impl<T> Deref for Reserved<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.node.value
    }
}

impl<T> DerefMut for Reserved<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.node.value
    }
}

pub struct Taken<T> {
    head: *mut Node<T>,
    len: usize,
}

unsafe impl<T: Send> Send for Taken<T> {}

impl<T> Iterator for Taken<T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        if self.head.is_null() {
            return None;
        }
        let node = unsafe { Box::from_raw(self.head) };
        self.head = node.next;
        self.len -= 1;
        Some(node.value)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<T> ExactSizeIterator for Taken<T> {}

impl<T> Drop for Taken<T> {
    fn drop(&mut self) {
        for _ in self.by_ref() {}
    }
}
