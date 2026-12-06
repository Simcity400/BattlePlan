#[cfg(test)]
#[global_allocator]
static TEST_ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

pub mod tail;

pub fn battle_id(combat: u64, first_hour: i32) -> String {
    format!("combat:{combat}:{first_hour}")
}

pub fn parse_id(id: &str) -> Option<(u64, i32)> {
    let mut parts = id.strip_prefix("combat:")?.split(':');
    let combat = parts.next()?.parse().ok()?;
    let first = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((combat, first))
}

pub fn parse_result_id(id: &str) -> Option<u64> {
    id.strip_prefix("result:")?.parse().ok()
}
