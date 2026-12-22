use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dataset::Identities;
use recording_line::{At, Generation};
use recording::{Cell, ColumnId, Field, Hour, Key, Keys, Line, Reader, Scalar, TableId};
use replay_data::rows::TableId as Recorded;
use replay_looks::Look;

use dataset::Facts;
use recording_facts::{Localised, refused};
use replay_identity::Identity;

use crate::scripted::Scripted;
use crate::{RunLooks, Stretch};

struct Held {
    end: Hour,
    lifetimes: Vec<(Key, Hour, Hour)>,
    unknown: Vec<(Hour, Hour)>,
}

fn column(table: Recorded, name: &str) -> Result<ColumnId, String> {
    let at = u16::try_from(dataset::fold::column(table, name)).map_err(|_| format!("{table:?} has no {name} column this build reads"))?;
    Ok(ColumnId { table: TableId::from(table), field: Field::Value(at) })
}

fn bytes(cell: Cell<'_>) -> Option<Vec<u8>> {
    match cell {
        Cell::Value(Scalar::Bytes(bytes)) => Some(bytes.into_owned()),
        _ => None,
    }
}

fn runs(reader: &Reader, line: &Line) -> Result<HashMap<u32, Arc<RunLooks>>, String> {
    let (Some(head), Some(tail)) = (line.stretches.first(), line.stretches.last()) else { return Ok(HashMap::new()) };
    let generation = Generation::new(0);
    let mut batch = reader.batch(&generation);
    let asked = batch.lifetimes(line, TableId::from(Recorded::LookSpans), head.first..=tail.last);
    let lives = batch.run(None).take(asked).map_err(refused)?;
    let mut held: BTreeMap<u32, Held> = BTreeMap::new();
    for lived in lives.stretches {
        let run = held.entry(lived.stretch.run.0).or_insert(Held { end: lived.stretch.last, lifetimes: Vec::new(), unknown: Vec::new() });
        run.end = run.end.max(lived.stretch.last);
        run.unknown.extend(lived.unknown);
        for (key, spans) in lived.keys {
            run.lifetimes.extend(spans.into_iter().map(|(first, last)| (key, first, last)));
        }
    }
    let (look, tag, boundary) = (column(Recorded::LookFacts, "look")?, column(Recorded::TagNames, "tag")?, column(Recorded::ReservedCountryNaming, "dynamic_tag_boundary")?);
    let at = |hour: Hour| At { revision: reader.revision(), line: line.id, hour };
    let mut batch = reader.batch(&generation);
    let asked: Vec<_> = held.values().map(|run| (batch.column(&at(run.end), look, Keys::All), batch.column(&at(run.end), tag, Keys::All), batch.column(&at(run.end), boundary, Keys::All))).collect();
    let mut answers = batch.run(None);
    let mut out = HashMap::with_capacity(held.len());
    for ((number, run), (looks_asked, tags_asked, boundary_asked)) in held.into_iter().zip(asked) {
        let (mut looks, mut raw_looks, mut tags) = (HashMap::new(), HashMap::new(), HashMap::new());
        let read = answers.take(looks_asked).map_err(refused)?;
        for (key, cell) in read.values.iter() {
            let Some(raw) = bytes(cell) else { continue };
            let decoded = Look::decode(&raw).map_err(|error| format!("a recorded look cannot be read: {error}"))?;
            looks.insert(key as u32, decoded);
            raw_looks.insert(key as u32, raw.into_boxed_slice());
        }
        drop(read);
        let read = answers.take(tags_asked).map_err(refused)?;
        for (key, cell) in read.values.iter() {
            let Some(raw) = bytes(cell) else { continue };
            tags.insert(key as u32, Arc::from(String::from_utf8_lossy(&raw).as_ref()));
        }
        drop(read);
        let read = answers.take(boundary_asked).map_err(refused)?;
        let first_dynamic = read.values.iter().find_map(|(_, cell)| match cell {
            Cell::Value(Scalar::Int(slot)) => u32::try_from(slot).ok(),
            Cell::Value(Scalar::Uint(slot)) => u32::try_from(slot).ok(),
            _ => None,
        });
        drop(read);
        out.insert(number, Arc::new(RunLooks::from_lifetimes(run.lifetimes, looks, raw_looks, tags, run.unknown).with_boundary(first_dynamic)));
    }
    Ok(out)
}

fn identities(reader: &Reader, line: &Line, localised: &Localised) -> Identities {
    let localisation = localised.get().map_err(|error| format!("Country names show tags: {error}"));
    let localisation = localisation.as_deref().map_err(String::as_str);
    let read = || -> Result<Identities, String> {
        let runs = runs(reader, line)?;
        let stretches: Vec<Stretch> = line.stretches.iter().map(|stretch| Stretch { run: stretch.run.0, first: stretch.first, last: stretch.last }).collect();
        let mut looks = |run: u32| -> io::Result<Arc<RunLooks>> {
            Ok(runs.get(&run).cloned().unwrap_or_else(|| Arc::new(RunLooks::from_lifetimes([], HashMap::new(), HashMap::new(), HashMap::new(), vec![(Hour::MIN, Hour::MAX)]))))
        };
        let mut scripted = Scripted::new(reader, line, localised.scripting());
        let mut expand = |run: u32, hour: i32, slot: u32, key: &str, text: &str| scripted.expand(run, hour, slot, key, text);
        let built = crate::build(&stretches, &mut looks, localisation, &mut expand, &AtomicBool::new(false)).map_err(|error| error.to_string())?;
        Ok(crate::identities(&built))
    };
    read().unwrap_or_else(|why| Identities::unavailable(format!("Country identities are not known: {why}")))
}

pub fn on_reader(reader: &Reader, line: &Line, session: Option<&Identity>, withheld: Option<&str>) -> Facts {
    on_reader_cached(reader, line, session, withheld, None, None)
}

pub fn on_reader_cached(
    reader: &Reader,
    line: &Line,
    session: Option<&Identity>,
    withheld: Option<&str>,
    cached_tenures: Option<dataset::tenures::Tenures>,
    cached_identities: Option<Identities>,
) -> Facts {
    let (facts, localised) = recording_facts::on_reader_with_tenures(reader, line, session, withheld, cached_tenures);
    let scripted = dataset::Scripted::with_source(Arc::new(crate::scripted::OnLine::new(reader.clone(), line.clone(), localised.clone())));
    let identities = match cached_identities {
        Some(identities) => identities,
        None => {
            let (reader, line) = (reader.clone(), line.clone());
            Identities::later(move || recording::run_inline(|| localised.scoped(|| identities(&reader, &line, &localised))))
        }
    };
    Facts { identities: Arc::new(identities), scripted: Arc::new(scripted), ..facts }
}
