//! recorded RECORDING OUT: every table at every hour of a recording, as today's app reads it, for `parity_collector`.
//!
//! OUT, little-endian: "BPROWS01", the number of tables u32, the first and the last hour i32. Then for each hour, for each table by its number: a word u8, and
//! the hour at which it was read last i32 (`i32::MIN` if nobody says). The word is 0 when everything behind it is as in the hour before, 1 for all rows and 2 for a part
//! of them (first how many are missing u32), both with the number of rows u32, their length u32 and the rows as the recorder's own codec writes them; 3 with the reason why
//! the table can't be told, 4 when the recording leaves it out, 5 with the reason why the codec refused the rows. A reason is its length u32 and its text.
use recording::{At, Choices, Generation, Limits, Reader};
use replay_frame::frame::TableView;
use replay_frame::rows::TableId;
use std::{error::Error, io::Write as _, sync::Arc};

fn put_text(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
}

fn told(view: &TableView) -> Vec<u8> {
    let mut out = Vec::new();
    let (rows, missing) = match view {
        TableView::Complete(rows) => (rows, None),
        TableView::Truncated { rows, missing } => (rows, Some(*missing)),
        TableView::Unavailable { reason } => {
            out.push(3);
            put_text(&mut out, reason);
            return out;
        }
        TableView::NotRecorded { .. } => return vec![4],
    };
    let mut bytes = Vec::new();
    if let Err(error) = rows.encode_rows(&mut bytes) {
        out.push(5);
        put_text(&mut out, &error.to_string());
        return out;
    }
    out.push(if missing.is_some() { 2 } else { 1 });
    if let Some(missing) = missing {
        out.extend_from_slice(&missing.to_le_bytes());
    }
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&bytes);
    out
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [recording, path] = &args[..] else { return Err("recorded RECORDING OUT".into()) };
    let file = Arc::new(std::fs::File::open(recording)?);
    let reader = Reader::open(file, Limits::ASSIGNED).map_err(|refused| format!("{refused:?}"))?;
    let [branch] = &reader.branches().branches[..] else { return Err("a recording with one branch is wanted".into()) };
    let line = reader.line(branch.id, &Choices::default()).map_err(|refused| format!("{refused:?}"))?;
    let (first, last) = (line.stretches[0].first, line.stretches[line.stretches.len() - 1].last);
    let tables = &TableId::ALL;
    let asked: Vec<recording::TableId> = tables.iter().map(|&table| recording::TableId::from(table)).collect();
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    out.write_all(b"BPROWS01")?;
    out.write_all(&(tables.len() as u32).to_le_bytes())?;
    out.write_all(&first.to_le_bytes())?;
    out.write_all(&last.to_le_bytes())?;
    let mut before: Vec<Vec<u8>> = vec![Vec::new(); tables.len()];
    let mut counts = [0_u64; 6];
    for hour in first..=last {
        let generation = Generation::new(1);
        let mut batch = reader.batch(&generation);
        let slot = batch.rows(&At { revision: reader.revision(), line: line.id, hour }, &asked);
        let mut answers = batch.run(None);
        let rows = answers.take(slot).map_err(|refusal| format!("hour {hour}: {refusal:?}"))?;
        let frame = rows.frame();
        for (at, &table) in tables.iter().enumerate() {
            let view = &frame.tables[table.index()];
            let now = told(view);
            let sampled = view.sampled_at().unwrap_or(i32::MIN);
            let is_same = now == before[at];
            counts[if is_same { 0 } else { now[0] as usize }] += 1;
            out.write_all(&[if is_same { 0 } else { now[0] }])?;
            out.write_all(&sampled.to_le_bytes())?;
            if !is_same {
                out.write_all(&now[1..])?;
                before[at] = now;
            }
        }
    }
    out.flush()?;
    println!("{} tables, hours {first} to {last}; as before {}, whole {}, in part {}, unavailable {}, left out {}, refused {}", tables.len(), counts[0], counts[1], counts[2], counts[3], counts[4], counts[5]);
    Ok(())
}
