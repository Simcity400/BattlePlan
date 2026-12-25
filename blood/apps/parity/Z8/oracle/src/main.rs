mod card;
mod drag;
mod hours;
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

fn tell(digest: Option<u64>) {
    if let Some(digest) = digest {
        pace::answer(digest);
    }
}

fn say_everything(at: usize) {
    pace::aside(true);
    pace::start();
    pace::hand();
    pace::mark();
    pace::timer(3_000_000);
    pace::mark();
    pace::wait();
    pace::stop();
    pace::aside(false);
    pace::answer(pace::hash(b"pace"));
    pace::behind(if pace::settled() { 0 } else { at as u32 % 3 });
    pace::sent(2);
    pace::card(1000, 3000, 2.5);
    pace::card_awaited(0, 1000, 1.0);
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
    let (mut held, mut drawn, mut drag) = (None, None, None);
    pace::open();
    while let Some(turn) = pace::next() {
        for round in 0..turn.rounds as usize {
            match turn.operation {
                2000 => {
                    pace::start();
                    pace::stop();
                }
                2001 | 2004 => {
                    if turn.operation == 2004 {
                        engine_heap::return_freed_memory_promptly();
                    }
                    let at = asked.hours[turn.input % asked.hours.len()];
                    pace::start();
                    pace::wait();
                    let reader = asked.open();
                    pace::mark();
                    pace::wait();
                    let line = asked.line(&reader, at.0);
                    let planes = asked.read(&reader, &line, &generation, at);
                    pace::stop();
                    tell(hours::digest(&planes));
                    if turn.operation == 2004 {
                        drop(planes);
                        drop(line);
                        drop(reader);
                        engine_heap::return_freed();
                    }
                }
                2002 | 2010 => {
                    let at = asked.hours[(turn.input + round) % asked.hours.len()];
                    let (reader, lines) = held.get_or_insert_with(|| {
                        let reader = asked.open();
                        let lines: Vec<_> = asked.hours.iter().map(|&(run, _)| (run, asked.line(&reader, run))).collect();
                        (reader, lines)
                    });
                    let line = &lines.iter().find(|held| held.0 == at.0).expect("a line of the run").1;
                    pace::start();
                    pace::wait();
                    let planes = asked.read(reader, line, &generation, at);
                    pace::stop();
                    tell(hours::digest(&planes));
                }
                2003 => {
                    let bytes = &pictures[turn.input % pictures.len()];
                    pace::start();
                    let pixels = picture(bytes);
                    pace::stop();
                    pace::answer(pace::hash(&pixels));
                }
                2011 => {
                    let at = asked.hours[(turn.input + round) % asked.hours.len()];
                    drag.get_or_insert_with(|| drag::Drag::new(asked.clone())).frame(at);
                }
                1004 => say_everything(round),
                1000..=1006 => {
                    let drawn = drawn.get_or_insert_with(|| card::Card::open(card));
                    match turn.operation {
                        1002 => drawn.layers(1, Duration::ZERO),
                        1003 => drawn.layers(1, Duration::from_millis(14)),
                        1005 => drawn.layers(turn.input as u32, Duration::ZERO),
                        1006 => drawn.keep(turn.input as u64),
                        blocking => drawn.empty(blocking == 1000),
                    }
                }
                other => panic!("there is no operation {other}"),
            }
        }
    }
}
