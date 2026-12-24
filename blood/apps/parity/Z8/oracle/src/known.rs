use rayon::prelude::*;
use std::hint::black_box;
use std::time::Duration;

use crate::pace;

const UNIT: u64 = 1_000_000;
const HELD: usize = 64 << 20;

fn work(units: u64) -> u64 {
    (0..units * UNIT).fold(units, |value, _| black_box(value.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(1)))
}

pub fn round(kind: usize, at: usize, held: &mut Vec<u8>) {
    pace::start();
    let mut found = match kind {
        2 => work(2),
        4 if at == 0 => work(5),
        _ => work(1),
    };
    match kind {
        3 => {
            pace::mark();
            found ^= (0..2u64).into_par_iter().map(|_| work(2)).reduce(|| 0, |a, b| a ^ b);
            pace::mark();
            std::thread::sleep(Duration::from_millis(3));
            pace::timer(3_000_000);
        }
        6 => {
            pace::mark();
            std::thread::scope(|scope| {
                for units in [1, 2, 3] {
                    scope.spawn(move || black_box(work(units)));
                }
            });
        }
        5 if held.is_empty() => *held = vec![1; HELD],
        _ => {}
    }
    pace::stop();
    black_box(found);
}
