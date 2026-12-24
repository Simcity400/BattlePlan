mod card;
mod hours;
mod known;
mod pace;

use hours::Asked;
use recording::Generation;
use std::io::Cursor;
use std::time::Duration;

#[global_allocator]
static ALLOCATOR: engine_heap::SegmentHeap = engine_heap::SegmentHeap;

const USAGE: &str = "z8-oracle one|all RECORDING HOURS COLUMNS CARD PICTURE ..";

fn picture(bytes: &[u8]) -> Vec<u8> {
    let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().expect("a picture");
    let mut pixels = vec![0; reader.output_buffer_size().expect("a size")];
    let told = reader.next_frame(&mut pixels).expect("a whole picture");
    pixels.truncate(told.buffer_size());
    pixels
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let [threads, recording, hours, columns, card, pictures @ ..] = words.as_slice() else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    let asked = Asked::new(recording, hours, columns, threads == "one");
    let pictures: Vec<Vec<u8>> = pictures.iter().map(|path| std::fs::read(path).expect("a picture")).collect();
    let generation = Generation::default();
    let (mut held, mut drawn, mut kept) = (None, None, Vec::new());
    assert!(pace::open() != 0, "the thread's clock stands still here");
    while let Some(turn) = pace::next() {
        for round in 0..turn.rounds as usize {
            match turn.operation {
                0 => {
                    pace::start();
                    pace::stop();
                }
                1 => {
                    let at = asked.hours[turn.input % asked.hours.len()];
                    pace::start();
                    let reader = asked.open();
                    pace::mark();
                    let line = asked.line(&reader, at.0);
                    let planes = asked.read(&reader, &line, &generation, at);
                    pace::stop();
                    pace::answer(hours::digest(&planes));
                }
                2 | 10 => {
                    let at = asked.hours[(turn.input + round) % asked.hours.len()];
                    let (reader, lines) = held.get_or_insert_with(|| {
                        let reader = asked.open();
                        let lines: Vec<_> = asked.hours.iter().map(|&(run, _)| (run, asked.line(&reader, run))).collect();
                        (reader, lines)
                    });
                    let line = &lines.iter().find(|held| held.0 == at.0).expect("a line of the run").1;
                    pace::start();
                    let planes = asked.read(reader, line, &generation, at);
                    pace::stop();
                    pace::answer(hours::digest(&planes));
                }
                3 => {
                    let bytes = &pictures[turn.input % pictures.len()];
                    pace::start();
                    let pixels = picture(bytes);
                    pace::stop();
                    pace::answer(pace::hash(&pixels));
                }
                4..=7 | 9 => {
                    let drawn = drawn.get_or_insert_with(|| card::Card::open(card));
                    match turn.operation {
                        4 => drawn.layers(turn.input as u32, Duration::ZERO),
                        7 => drawn.layers(turn.input as u32, Duration::from_millis(14)),
                        9 => drawn.keep(turn.input as u64),
                        blocking => drawn.empty(blocking == 5),
                    }
                }
                8 => known::round(turn.input, round, &mut kept),
                other => panic!("there is no operation {other}"),
            }
        }
    }
}
