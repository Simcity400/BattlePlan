
pub fn next_projection_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .expect("projection identity space exhausted")
}


pub mod actor_check;
pub mod gradient;
pub mod lane;
pub mod mesh_budget;
pub mod particle_shader;
pub mod pointlights;
pub mod post;
pub mod projection_fold;
pub mod tree_caster;
