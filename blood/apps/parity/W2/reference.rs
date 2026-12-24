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
    let count: u64 = std::env::var("COUNT").ok().and_then(|own| own.parse().ok()).unwrap_or(120);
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
