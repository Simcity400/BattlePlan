use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use recording_format::writer::cycle::chained_body;
use recording_format::{Cell, Class, Codec, ColumnKind, FileWriter, RecordingFile, Refresh, Revision, RunId, RunStart, Standing, StartReason, TableId, TableSpec};
use replay::campaign::file::{ResumeState, Saved};
use replay::campaign::recorded::{Recorded, Which};

const RUN: RunId = RunId(1);

fn records(runs: &[(u32, u64, i32)]) -> Vec<u8> {
    fn item(out: &mut Vec<u8>, body: &[u8]) {
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
    }
    fn text(out: &mut Vec<u8>, text: &str) {
        item(out, text.as_bytes());
    }
    fn varint(out: &mut Vec<u8>, mut value: u64) {
        while value >= 0x80 {
            out.push(value as u8 | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }
    let mut session = Vec::new();
    session.extend_from_slice(&1u64.to_le_bytes());
    session.extend_from_slice(&[0; 12]);
    session.extend_from_slice(&1u64.to_le_bytes());
    session.extend_from_slice(&[0, 0]);
    text(&mut session, "1.0");
    session.extend_from_slice(&[7; 72]);
    session.extend_from_slice(&[0; 8]);
    session.extend_from_slice(&1u32.to_le_bytes());
    text(&mut session, "english");
    text(&mut session, "made up");
    session.extend_from_slice(&[7; 32]);
    session.push(0);
    let mut body = b"H4CR\x01\x00".to_vec();
    body.extend_from_slice(&1u32.to_le_bytes());
    item(&mut body, &session);
    body.extend_from_slice(&(runs.len() as u32).to_le_bytes());
    for &(_, branch, first) in runs {
        let mut start = Vec::new();
        start.extend_from_slice(&branch.to_le_bytes());
        start.extend_from_slice(&1u64.to_le_bytes());
        start.push(0);
        start.extend_from_slice(&first.to_le_bytes());
        start.push(0);
        start.push(u8::from(branch != 1));
        item(&mut body, &start);
    }
    for _ in 0..5 {
        body.extend_from_slice(&0u32.to_le_bytes());
    }
    let mut chunk = Vec::new();
    varint(&mut chunk, body.len() as u64);
    chunk.extend_from_slice(&body);
    varint(&mut chunk, runs.len() as u64);
    for &(run, branch, first) in runs {
        varint(&mut chunk, u64::from(run));
        varint(&mut chunk, branch);
        chunk.push(0);
        varint(&mut chunk, u64::from(first as u32));
    }
    chunk
}

fn resume(saved: Saved) -> io::Result<Vec<u8>> {
    let mut state = ResumeState::outside(b"made up");
    state.saved = saved;
    let state = state.encode()?;
    let mut entry = 1u32.to_le_bytes().to_vec();
    entry.push(0);
    entry.extend_from_slice(&[0; 16]);
    entry.extend_from_slice(&(state.len() as u64).to_le_bytes());
    entry.extend_from_slice(&state);
    Ok(entry)
}

fn revision(file: &[u8]) -> io::Result<Revision> {
    Ok(RecordingFile::open(std::sync::Arc::new(file.to_vec())).map_err(io::Error::other)?.revision())
}

type Named = fn(&[Revision]) -> Saved;

fn made(saves: &[Named]) -> io::Result<(Vec<u8>, Vec<Revision>)> {
    let mut writer = FileWriter::create(Vec::new())?.with_codec(Codec::Zstd);
    let start = RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None };
    let table = writer.begin_run(RUN, start)?.declare(TableSpec::state(TableId::Recorded(200), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
    writer.named("recorder.records", &chained_body(None, &records(&[(1, 1, 0)])))?;
    let mut revisions = Vec::new();
    for (at, saved) in saves.iter().enumerate() {
        for hour in at as i32 * 12..at as i32 * 12 + 12 {
            let state = writer.run(RUN).expect("the run is open").state(table).expect("a state table");
            state.standing(Standing::Complete);
            let row = state.born(0);
            state.set(row, 0, Cell::number(i64::from(hour) * 3));
            writer.end_hour(RUN, hour)?;
        }
        writer.named("recorder.resume", &resume(saved(&revisions))?)?;
        writer.commit()?;
        revisions.push(revision(writer.sink())?);
    }
    Ok((writer.sink().clone(), revisions))
}

fn opened(path: &Path, which: Which) -> String {
    match Recorded::open_as(path, which) {
        Ok(held) => {
            let revision = held.revision();
            format!("revision {} length {} damaged {} hours {:?}", revision.number, revision.length, held.damaged_parts, held.hour_span())
        }
        Err(why) => why.to_string(),
    }
}

fn main() -> io::Result<()> {
    let folder = PathBuf::from(std::env::args().nth(1).ok_or_else(|| io::Error::other("a folder is needed"))?);
    if folder.is_file() {
        println!("saved: {}\nnewest: {}", opened(&folder, Which::Saved), opened(&folder, Which::Newest));
        return Ok(());
    }
    std::fs::create_dir_all(&folder)?;
    let cases: [(&str, &[Named]); 5] = [
        ("saved", &[|_| Saved::No, |_| Saved::This, |held| Saved::Earlier(held[1]), |held| Saved::Earlier(held[1]), |_| Saved::This, |held| Saved::Earlier(held[4])]),
        ("saved-wrong", &[|_| Saved::This, |held| Saved::Earlier(Revision { root: [3; 16], ..held[0] })]),
        ("saved-number", &[|_| Saved::This, |held| Saved::Earlier(Revision { number: 9, ..held[0] })]),
        ("saved-short", &[|_| Saved::This, |held| Saved::Earlier(Revision { length: 60, ..held[0] })]),
        ("saved-long", &[|_| Saved::This, |held| Saved::Earlier(Revision { length: 1 << 40, ..held[0] })]),
    ];
    let mut answers = String::new();
    let place = folder.join("case.tmp");
    for (name, saves) in cases {
        let (file, revisions) = made(saves)?;
        std::fs::write(folder.join(format!("{name}.recording")), &file)?;
        for held in &revisions {
            let length = held.length as usize;
            let whole = file[..length].to_vec();
            let mut longer = whole.clone();
            longer.extend_from_slice(&[0; 100]);
            let mut hurt = whole.clone();
            hurt[length - 1] ^= 0x20;
            for (what, bytes) in [("whole", whole), ("longer", longer), ("hurt", hurt)] {
                std::fs::write(&place, &bytes)?;
                for (which, asked) in [("saved", Which::Saved), ("newest", Which::Newest)] {
                    writeln!(answers, "{name}\t{length}\t{what}\t{which}\t{}", opened(&place, asked)).map_err(io::Error::other)?;
                }
            }
        }
    }
    std::fs::remove_file(&place)?;
    std::fs::write(folder.join("saved.answers"), answers)
}
