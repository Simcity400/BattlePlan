#[path = "bench.rs"]
mod bench;
#[path = "drive.rs"]
mod drive;
#[path = "given.rs"]
mod given;
#[path = "look.rs"]
mod look;
#[path = "p.rs"]
mod p;
#[path = "play.rs"]
mod play;
#[path = "tables.rs"]
mod tables;

fn main() {
    widget_frame::install();
    let asked: Vec<String> = std::env::args().skip(1).collect();
    let (dir, wanted) = asked.split_first().expect("a folder");
    if wanted.first().is_some_and(|own| own == "largest") {
        return largest();
    }
    if wanted.first().is_some_and(|own| own == "bench") {
        return bench::bench(dir);
    }
    let count: u64 = std::env::var("COUNT").ok().and_then(|own| own.parse().ok()).unwrap_or(120);
    if wanted.first().is_some_and(|own| own == "keep") {
        return bench::keep(dir, count);
    }
    for part in 0..8u64 {
        let name = format!("tables-{part}");
        if !wanted.is_empty() && !wanted.contains(&name) {
            continue;
        }
        let (mut draws, mut stage) = (p::Draws::new(&name), drive::Stage::new());
        play::tables(&mut draws, &mut stage, part * 1000, count);
        stage.given.n(0);
        let bytes: Vec<u8> = stage.given.0.iter().flat_map(|value| value.to_le_bytes()).collect();
        std::fs::write(format!("{dir}/{name}.draws"), bytes).unwrap();
        println!("{name}: {} lines", stage.out.lines().count());
        if std::env::var_os("NOTES").is_some() {
            std::fs::write(format!("{dir}/{name}.notes"), &stage.notes).unwrap();
        }
        std::fs::write(format!("{dir}/{name}.rust"), &stage.out).unwrap();
    }
}
fn largest() {
    let mut d = p::Draws::new("largest");
    for (count, most, range) in [(40u64, 7usize, 12u64), (64, 20, 9), (90, 33, 30), (24, 5, 3)] {
        let all: Vec<i64> = (0..count).map(|_| (1 + d.below(range)) as i64 * if d.one_in(2) { 1 } else { -1 }).collect();
        let mut held: Vec<(f64, i64)> = all.iter().map(|&x| ((x as f64).abs(), x)).collect();
        held.select_nth_unstable_by(most - 1, |a, b| b.0.total_cmp(&a.0));
        println!("{most} {all:?} {:?}", held[..most].iter().map(|own| own.1).collect::<Vec<_>>());
    }
}
