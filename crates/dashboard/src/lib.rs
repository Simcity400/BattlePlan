
#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

pub mod answer;
pub mod content_check;
pub mod products;
pub mod reply_check;
pub mod panel;
pub mod service;
mod strip;

pub use service::Service;
pub use strip::patch;
