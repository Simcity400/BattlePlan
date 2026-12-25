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
mod breakdowns;
mod cost;
mod drive;
mod given;
mod kit;
mod lanes;
mod matrices;

use p::Draws;

fn main() {
    widget_frame::install();
    let given: Vec<String> = std::env::args().skip(1).collect();
    let (dir, wanted) = given.split_first().expect("a folder");
    if wanted.first().is_some_and(|own| own == "cost") {
        return cost::cost(dir, &wanted[1..]);
    }
    let again = std::env::var("AGAIN").unwrap_or_default();
    let parts: [(&str, fn(&mut Draws, &mut given::Given, &mut String)); 6] = [("breakdowns", breakdowns::breakdowns), ("lanes", lanes::lanes), ("matrices", matrices::matrices), ("cells", matrices::cells), ("held-lanes", lanes::held), ("held-matrices", matrices::held)];
    for (name, make) in parts {
        if !wanted.is_empty() && !wanted.iter().any(|w| w == name) {
            continue;
        }
        let (mut draws, mut script, mut out) = (Draws::new(&format!("{name}{again}")), given::Given::default(), String::new());
        make(&mut draws, &mut script, &mut out);
        std::fs::write(format!("{dir}/{name}.given"), &script.text).unwrap();
        println!("{name}: {} lines", out.lines().count());
        std::fs::write(format!("{dir}/{name}.rust"), out).unwrap();
    }
}
