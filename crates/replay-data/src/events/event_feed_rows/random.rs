/// The game reseeds the event scope before applying a selected option.
pub fn scope_seed(seed: u32) -> u32 {
    lane(seed, 0x205a_d647, 0xb4f3_c315, 0x387a_9f3a)
}

fn lane(seed: u32, first: u32, add: u32, last: u32) -> u32 {
    let value = seed.wrapping_mul(first);
    let value = (value ^ (value >> 8)).wrapping_add(add);
    let value = ((value << 8) ^ value).wrapping_mul(last);
    value ^ (value >> 8)
}

pub fn scope_counter(seed: u32) -> u32 {
    lane(seed, 0x7eb8_da44, 0x10d8_365e, 0x6d22_f31b)
}

pub fn scoped_draw(seed: u32, counter: u32) -> i32 {
    (scoped_word(seed, counter) & 0x7fff_ffff) as i32
}

pub fn scoped_word(seed: u32, counter: u32) -> u32 {
    let value = counter.wrapping_sub(seed.wrapping_mul(0x4ad6_85b3));
    let value = (value ^ (value >> 8)).wrapping_add(0x68e3_1da4);
    let value = ((value << 8) ^ value).wrapping_mul(0x1b56_c4e9);
    let value = (value ^ (value >> 8)).wrapping_mul(0x92d6_8ca2);
    value ^ (value >> 8)
}
