mod native {
    unsafe extern "C" {
        pub safe fn pace_open();
        pub safe fn pace_next() -> i32;
        pub safe fn pace_operation() -> u32;
        pub safe fn pace_input() -> u32;
        pub safe fn pace_rounds() -> u32;
        pub safe fn pace_start();
        pub safe fn pace_mark();
        pub safe fn pace_hand();
        pub safe fn pace_wait();
        pub safe fn pace_timer(ns: u64);
        pub safe fn pace_aside(begins: i32);
        pub safe fn pace_stop();
        pub safe fn pace_settled() -> i32;
        pub safe fn pace_answer(digest: u64);
        pub safe fn pace_behind(hours: u32);
        pub safe fn pace_card(from: u64, to: u64, ns_a_tick: f64);
        pub safe fn pace_card_awaited(from: u64, to: u64, ns_a_tick: f64);
        pub safe fn pace_sent(count: u32);
    }
}

pub use native::{
    pace_answer as answer, pace_behind as behind, pace_card as card, pace_card_awaited as card_awaited, pace_hand as hand, pace_mark as mark, pace_open as open, pace_sent as sent, pace_start as start, pace_stop as stop,
    pace_timer as timer, pace_wait as wait,
};

pub struct Turn {
    pub operation: u32,
    pub input: usize,
    pub rounds: u32,
}

pub fn next() -> Option<Turn> {
    (native::pace_next() != 0).then(|| Turn { operation: native::pace_operation(), input: native::pace_input() as usize, rounds: native::pace_rounds() })
}

pub fn aside(begins: bool) {
    native::pace_aside(i32::from(begins));
}

pub fn settled() -> bool {
    native::pace_settled() != 0
}

fn mix(value: u64) -> u64 {
    let x = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let y = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    y ^ (y >> 31)
}

pub fn folded(digest: u64, value: u64) -> u64 {
    mix(digest.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ value)
}

pub fn hash(bytes: &[u8]) -> u64 {
    let mut words = bytes.chunks_exact(8);
    let mut digest = folded(0, bytes.len() as u64);
    for word in &mut words {
        digest = folded(digest, u64::from_le_bytes(word.try_into().expect("eight bytes")));
    }
    let mut last = [0u8; 8];
    last[..words.remainder().len()].copy_from_slice(words.remainder());
    folded(digest, u64::from_le_bytes(last))
}
