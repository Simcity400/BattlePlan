//! Writes what the Rust app's own code says about damaged revisions and long zstd frames, for the tests of pkg/record/file
//! and pkg/codec/zstd. All values are made up.
//!
//! It is an example of the `recording-format` crate. In a checkout of the app at 19f46a0997:
//!
//!     cp blood/parity/R3/vectors.rs crates/recording-format/examples/
//!     python tools/cargo.py --local run --release -p recording-format --example vectors -- blood/pkg
use std::fmt::Write;
use std::sync::Arc;

use engine_allocation::zstd::Compressor;
use recording_format::{
    Cell, Class, Codec, ColumnKind, Compression, FileWriter, RecordingFile, Refresh, RunId, RunStart, Standing, StartReason, TableId, TableSpec,
};

const FOOTER_BYTES: usize = 40;

/// A recording of 60 hours that was committed five times.
fn revisions() -> std::io::Result<Vec<u8>> {
    let mut writer = FileWriter::create(Vec::new())?.with_codec(Codec::Zstd);
    let run = RunId(0);
    let start = RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None };
    let fields = [(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Rare)];
    let table = writer.begin_run(run, start)?.declare(TableSpec::state(TableId::Recorded(200), Refresh::Hourly, false, &fields));
    for hour in 0..60 {
        let state = writer.run(run).expect("the run is open").state(table).expect("a state table");
        state.standing(Standing::Complete);
        for key in 0..3u32 {
            let row = state.born(u128::from(key));
            state.set(row, 0, Cell::number(i64::from(hour / (key as i32 + 1))));
            state.set(row, 1, Cell::number(i64::from(hour / 37)));
        }
        writer.end_hour(run, hour)?;
        if hour % 12 == 11 {
            writer.commit()?;
        }
    }
    Ok(writer.into_sink())
}

/// Where the revision that opens ends and how many damaged ones lie behind it, or why none opens.
fn answer(bytes: Vec<u8>) -> String {
    match RecordingFile::open(Arc::new(bytes)) {
        Ok(file) => format!("{} {}", file.revision().length, file.damaged_roots()),
        Err(refused) => refused.to_string(),
    }
}

/// One line for each stretch of places with the same answer.
fn answers(out: &mut String, kind: &str, count: usize, answer: impl Fn(usize) -> String) {
    let mut first = 0;
    let mut held = answer(0);
    for at in 1..=count {
        let next = if at < count { answer(at) } else { String::new() };
        if next != held {
            writeln!(out, "{kind}\t{first}\t{}\t{held}", at - 1).expect("a string takes it");
            (first, held) = (at, next);
        }
    }
}

fn flipped(file: &[u8], at: usize) -> Vec<u8> {
    let mut bytes = file.to_vec();
    bytes[at] ^= 0x20;
    bytes
}

fn damaged(file: &[u8]) -> String {
    let mut out = String::new();
    answers(&mut out, "cut", file.len(), |at| answer(file[..at].to_vec()));
    answers(&mut out, "flip", file.len(), |at| answer(flipped(file, at)));
    let hurt = flipped(file, file.len() - 1);
    answers(&mut out, "flip-another", file.len() - 1, |at| answer(flipped(&hurt, at)));
    let first = (0..file.len()).find(|&at| RecordingFile::open(Arc::new(file[..at].to_vec())).is_ok()).expect("a first revision");
    answers(&mut out, "flip-first", first, |at| answer(flipped(&file[..first], at)));
    // The last footer lies across two of the stretches that the search reads.
    let from = file.len() - FOOTER_BYTES - 4;
    answers(&mut out, "flip-before-zeros", FOOTER_BYTES + 4, |at| {
        let mut bytes = flipped(file, from + at);
        bytes.resize(file.len() + (1 << 16) - 1, 0);
        answer(bytes)
    });
    out
}

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        self.0 >> 24
    }

    /// Bytes that change their character every now and then, which is where the library ends a block early.
    fn bytes(&mut self, count: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(count);
        while bytes.len() < count {
            let (length, kind, row) = (1_000 + self.next() % 90_000, self.next() % 4, self.next() % 40);
            for at in 0..length.min((count - bytes.len()) as u64) {
                bytes.push(match kind {
                    0 => self.next() as u8,
                    1 => (self.next() % 5 * 40) as u8,
                    2 => (at % 24 * (row + at / 240) % 251) as u8,
                    _ => (at / 700) as u8,
                });
            }
        }
        bytes
    }
}

struct Frames {
    text: String,
    lines: u64,
}

impl Frames {
    /// Notes a frame of noise that begins with the number of its line.
    fn add(&mut self, way: &str, (level, window, long): (i32, u32, bool), sizes: &[usize], pack: impl FnOnce(&[Vec<u8>]) -> Vec<u8>) {
        self.lines += 1;
        let mut noise = Noise(self.lines);
        let raws: Vec<Vec<u8>> = sizes.iter().map(|&size| noise.bytes(size)).collect();
        let stored = pack(&raws);
        let sizes: Vec<String> = sizes.iter().map(usize::to_string).collect();
        let digest = &blake3::hash(&stored).to_hex()[..32];
        writeln!(self.text, "{way}\t{level}\t{window}\t{}\t{}\t{}\t{digest}", u8::from(long), sizes.join(","), stored.len()).expect("a string takes it");
    }
}

fn zstd((codec, stored): (Codec, Vec<u8>)) -> Vec<u8> {
    assert_eq!(codec, Codec::Zstd);
    stored
}

/// As `new_compressor` of codec.rs, which is private to its crate.
fn compressor(level: i32, window: u32) -> Compressor {
    let mut made = Compressor::new(level).expect("a compressor");
    made.cap_window(level, window).expect("a window");
    made.disable_content_size().expect("no content size");
    made
}

fn frames() -> String {
    let mut frames = Frames { text: String::new(), lines: 0 };
    for size in [262_145, 300_001, 524_288, 1_000_000, 3_805_717] {
        frames.add("long", (6, 18, false), &[size], |raws| zstd(Codec::Zstd.compress(raws[0].clone())));
        frames.add("long", (12, 18, false), &[size], |raws| zstd(Codec::Zstd.compress_settled(raws[0].clone())));
        frames.add("long", (1, 15, false), &[size], |raws| recording_format::codec::zstd_compress_fast(&raws[0]).expect("a frame"));
    }
    frames.add("long", (12, 22, true), &[(8 << 20) + 12_345], |raws| zstd(Codec::Zstd.compress_settled(raws[0].clone())));
    for sizes in [&[70_000, 5, 200_000, 0, 131_072, 900_000][..], &[300_000, 393_216], &[1, 1_500_000], &[900_000, 40]] {
        let parts = |raws: &[Vec<u8>], settled: bool| {
            let parts: Vec<&[u8]> = raws.iter().map(Vec::as_slice).collect();
            zstd(if settled { Codec::Zstd.compress_parts_settled(&parts) } else { Codec::Zstd.compress_parts(&parts) })
        };
        frames.add("parts", (6, 18, false), sizes, |raws| parts(raws, false));
        frames.add("parts", (12, 18, false), sizes, |raws| parts(raws, true));
    }
    // As the tightener does it: its two lists stay from one frame to the next, and the second begins with 25 bytes that name the base.
    let (mut alone, mut based) = (compressor(19, 18), compressor(19, 23));
    let (mut stored, mut on_base) = (Vec::new(), Vec::new());
    for size in [900_000, 131_072, 262_144, 130_900, 393_216, 40_000, 524_288] {
        frames.add("steps", (19, 18, false), &[size], |raws| {
            stored.clear();
            assert!(alone.compress_stream_while(&raws[0], &mut stored, &mut || true).expect("a frame"));
            stored.clone()
        });
        frames.add("based", (19, 23, false), &[200_000, size], |raws| {
            on_base.clear();
            on_base.extend_from_slice(&[0; 25]);
            assert!(based.compress_prefixed_while(&raws[0], &raws.concat()[100_000..], &mut on_base, &mut || true).expect("a frame"));
            on_base[25..].to_vec()
        });
    }
    frames.text
}

fn main() -> std::io::Result<()> {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("the folder blood/pkg"));
    let file = revisions()?;
    std::fs::write(folder.join("record/vectors/revisions.recording"), &file)?;
    std::fs::write(folder.join("record/vectors/revisions.answers"), damaged(&file))?;
    std::fs::write(folder.join("codec/vectors/frames.txt"), frames())
}
