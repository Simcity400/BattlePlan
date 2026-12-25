//! What the callbacks cost in an hour of the recorded day: its calls once more, over real memory that holds what they have read, with a game's function that does nothing.
//!
//! The registries stand switched off here, so today's app costs more than this in the game.
use crate::playing;
use std::{collections::BTreeMap, error::Error, hint::black_box, time::Instant};

#[link(name = "kernel32")]
unsafe extern "system" { fn VirtualAlloc(at: usize, bytes: usize, how: u32, access: u32) -> usize; }
pub unsafe extern "system-unwind" fn nothing() -> usize { 0 }

struct Given { which: usize, args: [u64; 8], caller: u64, tags: [u64; 2] }

/// 128 MB, more than any cache holds: whoever has gone over it finds nothing of ours near any more, as after the game's own work of an hour.
fn go_far(far: &mut [u64]) { for i in 0..far.len() / 8 { far[i * 8] = black_box(far[i * 8]).wrapping_add(i as u64) } }

pub fn run(day: &str, hour: usize, rounds: usize, out: &str) -> Result<(), Box<dyn Error>> {
    let bytes = std::fs::read(day)?;
    let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()) as usize;
    let mut at = 8;
    let hooks: BTreeMap<usize, usize> = playing().hooks.iter().enumerate().map(|(i, hook)| (hook.site, i)).collect();
    let hex = |word: &str| u64::from_str_radix(word, 16).unwrap();
    let (mut calls, mut blocks) = (Vec::new(), std::collections::BTreeSet::new());
    // What was read in the hours before is still there.
    for _ in 0..=hour {
        let text = std::str::from_utf8(&bytes[at + 16..at + 16 + word(at + 8)])?;
        at += 16 + text.len();
        calls.clear();
    for line in text.lines() {
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "W" => {
                let (address, count) = (hex(words[1]) as usize, words[2].len() / 2);
                for block in address / 0x1_0000..=(address + count - 1) / 0x1_0000 {
                    if blocks.insert(block) && unsafe { VirtualAlloc(block * 0x1_0000, 0x1_0000, 0x3000, 4) } != block * 0x1_0000 { return Err(format!("the block {block:x} is taken").into()) }
                }
                for i in 0..count { unsafe { ((address + i) as *mut u8).write_volatile(hex(&words[2][i * 2..i * 2 + 2]) as u8) } }
            }
            "C" => {
                let numbers: Vec<u64> = words[1..].iter().map(|word| hex(word)).collect();
                calls.push(Given { which: hooks[&(numbers[0] as usize)], caller: numbers[1], tags: [numbers[2], numbers[3]], args: std::array::from_fn(|i| numbers[4 + i]) });
            }
            _ => {}
        }
    }
    }
    let mut by_site: BTreeMap<usize, Vec<&Given>> = BTreeMap::new();
    for call in &calls { by_site.entry(playing().hooks[call.which].site).or_default().push(call) }
    let mut far = vec![1u64; 1 << 24];
    let took = |calls: &[&Given], far: &mut [u64]| {
        let mut all: Vec<u64> = (0..rounds).map(|_| {
            go_far(far);
            let begun = Instant::now();
            for call in calls { black_box(playing().run(call.which, call.args, call.caller, call.tags)); }
            begun.elapsed().as_nanos() as u64
        }).collect();
        collector_hooks::journal::take();
        collector_observers::event_feed_observer::parity::take();
        let first = all[0];
        all.sort_unstable();
        (all[rounds / 2], first)
    };
    let whole: Vec<&Given> = calls.iter().collect();
    let mut text = String::new();
    for (name, search, is_cold) in [("all", "search", false), ("cold", "coldsearch", true)] {
    let far: &mut [u64] = if is_cold { &mut far } else { &mut [] };
    let (middle, first) = took(&whole, far);
    text += &format!("{name} {} {middle} {first}\n", calls.len());
    // What of that is the test's own: it asks for each call whose callback it is.
    let mut all: Vec<u64> = (0..rounds).map(|_| {
        go_far(far);
        let begun = Instant::now();
        for call in &whole { black_box(playing().run_nothing(call.which, call.args, call.caller, call.tags)); }
        begun.elapsed().as_nanos() as u64
    }).collect();
    let first = all[0];
    all.sort_unstable();
    text += &format!("{search} {} {} {first}\n", whole.len(), all[rounds / 2]);
    }
    for (site, calls) in &by_site { let (middle, first) = took(calls, &mut []); text += &format!("{site:x} {} {middle} {first}\n", calls.len()) }
    std::fs::write(out, text)?;
    Ok(())
}
