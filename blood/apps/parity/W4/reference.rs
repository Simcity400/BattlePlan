#![allow(dead_code)]
mod p;
mod axis;
mod body;
mod fit;
mod lists;
mod marks;
mod moves;
mod series;
mod value;
mod widgets;
mod words;
mod chart;
mod timeline;
mod drive;
mod bench;
mod given;

use p::Draws;

fn main() {
    widget_frame::install();
    let given: Vec<String> = std::env::args().skip(1).collect();
    if let [first, shape] = given.as_slice() && first == "bench" {
        std::fs::write("bench-rust.txt", bench::bench(shape)).unwrap();
        return;
    }
    let (dir, wanted) = given.split_first().expect("a folder");
    let parts: [(&str, fn(&mut Draws, &mut given::Given, &mut String)); 2] = [("charts", chart::charts), ("timelines", timeline::timelines)];
    for (name, make) in parts {
        if !wanted.is_empty() && !wanted.iter().any(|w| w == name) {
            continue;
        }
        let drawn = std::env::var("AGAIN").map_or_else(|_| name.to_owned(), |n| format!("{name} {n}"));
        let (mut draws, mut script, mut out) = (Draws::new(&drawn), given::Given::default(), String::new());
        make(&mut draws, &mut script, &mut out);
        std::fs::write(format!("{dir}/{name}.given"), &script.text).unwrap();
        println!("{name}: {} lines", out.lines().count());
        std::fs::write(format!("{dir}/{name}.rust"), out).unwrap();
    }
}
