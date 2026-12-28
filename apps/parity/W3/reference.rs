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
mod bars;
mod cards;
mod cost;
mod drive;
mod flows;
mod given;
mod meters;
mod upgrades;

use p::Draws;

fn main() {
    widget_frame::install();
    let given: Vec<String> = std::env::args().skip(1).collect();
    let (dir, wanted) = given.split_first().expect("a folder");
    if let [first, names @ ..] = wanted && first == "cost" {
        return cost::cost(dir, names);
    }
    let parts: [(&str, fn(&mut Draws, &mut given::Given, &mut String)); 12] = [("bars-made", bars::made), ("bars-calm", bars::calm), ("flows-calm", flows::calm), ("meters-calm", meters::calm), ("cards-calm", cards::calm), ("bars-asked", bars::asked), ("bars", bars::bars), ("flows", flows::flows), ("meters", meters::meters), ("cards", cards::cards), ("upgrades", upgrades::upgrades), ("upgrades-calm", upgrades::calm)];
    for (name, make) in parts {
        if !wanted.is_empty() && !wanted.iter().any(|w| w == name) {
            continue;
        }
        let (mut draws, mut script, mut out) = (Draws::new(name), given::Given::default(), String::new());
        make(&mut draws, &mut script, &mut out);
        std::fs::write(format!("{dir}/{name}.given"), &script.text).unwrap();
        println!("{name}: {} lines", out.lines().count());
        std::fs::write(format!("{dir}/{name}.rust"), out).unwrap();
    }
}
