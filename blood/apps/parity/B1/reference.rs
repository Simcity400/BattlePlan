//! What the Rust app's own crates answer, for blood/apps/parity/B1 to be compared with.
//! usage: reference DIR. Writes for each part DIR/PART.draws, the numbers that make the inputs, and DIR/PART.rust.
//! Every number that an input is made of comes from `Draws::next`, so the Blood side gets it from the file.
use std::fmt::Write as _;

mod p;
use p::{Draws, p, words};
#[path = "reference_model.rs"]
mod model;
#[path = "reference_values.rs"]
mod values;

fn part(dir: &str, name: &str, make: fn(&mut Draws, &mut String)) {
    let (mut draws, mut out) = (Draws::new(name), String::new());
    make(&mut draws, &mut out);
    let bytes: Vec<u8> = draws.log.iter().flat_map(|value| value.to_le_bytes()).collect();
    std::fs::write(format!("{dir}/{name}.draws"), bytes).unwrap();
    println!("{name}: {} lines", out.lines().count());
    std::fs::write(format!("{dir}/{name}.rust"), out).unwrap();
}

fn main() {
    let dir = std::env::args().nth(1).expect("a folder");
    std::panic::set_hook(Box::new(|_| {}));
    part(&dir, "time", values::time);
    part(&dir, "values", values::values);
    part(&dir, "land", values::land);
    part(&dir, "fuel", values::fuel);
    part(&dir, "air", model::air);
    part(&dir, "model", model::model);
    part(&dir, "battles", model::battles);
    part(&dir, "wars", model::wars);
    part(&dir, "peace", model::peace);
    part(&dir, "folders", values::folders);
}
