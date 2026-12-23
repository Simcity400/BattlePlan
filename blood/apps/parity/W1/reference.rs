//! The Rust side of unit W1: draws inputs, writes them to DIR/PART.draws and its answers to DIR/PART.rust.
#[path = "p.rs"]
mod p;
use p::Draws;
#[path = "reference_axis.rs"]
mod axis;
#[path = "reference_body.rs"]
mod body;
#[path = "reference_fit.rs"]
mod fit;
#[path = "reference_series.rs"]
mod series;
#[path = "reference_value.rs"]
mod value;
#[path = "reference_words.rs"]
mod words;

fn main() {
    let given: Vec<String> = std::env::args().skip(1).collect();
    let (dir, wanted) = given.split_first().expect("a folder");
    let parts: [(&str, fn(&mut Draws, &mut String)); 17] = [
        ("numbers", value::numbers),
        ("figures", value::figures),
        ("order", value::order),
        ("formats", value::formats),
        ("shares", value::shares),
        ("written", value::written),
        ("dates", value::dates),
        ("body", body::body),
        ("series", series::series),
        ("frame", words::frame),
        ("drills", words::drills),
        ("cards", words::cards),
        ("fits", fit::fits),
        ("colours", fit::colours),
        ("legends", fit::legends),
        ("rooms", axis::rooms),
        ("axes", axis::axis),
    ];
    for (name, make) in parts {
        if !wanted.is_empty() && !wanted.iter().any(|w| w == name) {
            continue;
        }
        let (mut draws, mut out) = (Draws::new(name), String::new());
        make(&mut draws, &mut out);
        let bytes: Vec<u8> = draws.log.iter().flat_map(|value| value.to_le_bytes()).collect();
        std::fs::write(format!("{dir}/{name}.draws"), bytes).unwrap();
        println!("{name}: {} lines", out.lines().count());
        std::fs::write(format!("{dir}/{name}.rust"), out).unwrap();
    }
}
