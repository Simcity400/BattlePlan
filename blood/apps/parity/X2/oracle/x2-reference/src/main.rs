mod boxes;
mod cost;
mod fields;
mod pages;
mod popups;
mod random;
mod spoken;
mod spots;
mod words;

use std::fmt::Write as _;

fn main() {
    widget_frame::install();
    let given: Vec<String> = std::env::args().skip(1).collect();
    if given == ["cost"] {
        return cost::cost();
    }
    let [part, out, seed, count] = given.as_slice() else {
        eprintln!("usage: x2-reference PART OUT SEED COUNT");
        std::process::exit(2);
    };
    let mut r = random::Random::new(seed.parse().expect("a number"));
    let count: usize = count.parse().expect("a number");
    let mut text = String::new();
    match part.as_str() {
        "boxes" => boxes::boxes(&mut r, count),
        "pages" => pages::pages(&mut r, count),
        "popups" => popups::popups(&mut r, count, &mut text),
        "fields" => fields::fields(&mut r, count, &mut text),
        "spots" => spots::spots(&mut r, count, &mut text),
        "spoken" => spoken::spoken(&mut r, count, &mut text),
        "words" => words::words(&mut r, count, &mut text),
        "reasons" => words::reasons(&mut r, count, &mut text),
        "letters" => {
            let mut from = None;
            for c in 0..=0x11_0000_u32 {
                let on = char::from_u32(c).is_some_and(char::is_alphanumeric);
                match (on, from) {
                    (true, None) => from = Some(c),
                    (false, Some(first)) => {
                        let _ = writeln!(text, "{first:x} {:x}", c - 1);
                        from = None;
                    }
                    _ => {}
                }
            }
        }
        _ => std::process::exit(2),
    }
    if !text.is_empty() {
        std::fs::write(out, text).expect("the file can be written");
    }
}
