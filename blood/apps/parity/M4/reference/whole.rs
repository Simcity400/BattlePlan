//! What the app's own rebuild makes of `map.engaged` for a whole recording, read back through the app's reader at every hour.
use crate::Out;
use engagement_fold::form;
use recorder_forms::recorded::{OpenControl, Refreshed, refresh};
use recording::{At, Cell, ColumnId, Field, Follow, Generation, Keys, Standing, TableId};
use replay::campaign::recorded::Threads;
use std::{collections::BTreeMap, io, path::Path, time::Instant};

fn refused(why: recording::Refusal) -> io::Error {
    io::Error::other(format!("{why:?}"))
}

pub fn told(out: &mut Out, recording: &str, cache: &str) -> io::Result<()> {
    catalogue::install(&catalogue_native::REGISTRY);
    let wanted = recorder_forms::cache::groups_for_dataset(form::NAME).into_iter().collect();
    let control = OpenControl { wanted_groups: Some(wanted), cache_root: Some(Path::new(cache).join("forms")), ..Default::default() };
    let begun = Instant::now();
    let viewed = match refresh(Path::new(recording), Threads::Global, &control, || {}, None)? {
        Refreshed::Updated { viewed, .. } => *viewed,
        Refreshed::Kept(views) => return Err(io::Error::other(format!("nothing was rebuilt: {views:?}"))),
    };
    eprintln!("rebuilt in {} ms", begun.elapsed().as_millis());
    let reader = viewed.recorded.reader();
    let table = TableId::Form(reader.form(form::NAME, form::VERSION).current().ok_or_else(|| io::Error::other("the form did not come"))?);
    let generation = Generation::new(0);
    let choices = recording::Choices::default();
    let mut told = BTreeMap::new();
    for branch in reader.branches().tips(&choices) {
        let line = reader.line(branch.id, &choices).map_err(io::Error::other)?;
        for stretch in line.stretches.iter() {
            for hour in stretch.first..=stretch.last {
                if told.contains_key(&(stretch.run.0, hour)) {
                    continue;
                }
                let at = At { revision: reader.revision(), line: line.id, hour };
                let mut batch = reader.batch(&generation);
                batch.follow(Follow::Capped);
                let alive = batch.alive(&at, table, Keys::All);
                let values = batch.column(&at, ColumnId { table, field: Field::Value(form::VALUE) }, Keys::All);
                let mut answers = batch.run(None);
                let (alive, values) = (answers.take(alive).map_err(refused)?, answers.take(values).map_err(refused)?);
                let mut rows = BTreeMap::new();
                for (key, _) in alive.keys.iter() {
                    let Cell::Value(scalar) = values.values.get(key) else { return Err(io::Error::other(format!("row {key:x} has no number at hour {hour}"))) };
                    rows.insert(key, i64::try_from(scalar.number().unwrap()).unwrap());
                }
                let mut sum = 0xcbf2_9ce4_8422_2325u64;
                for (key, number) in &rows {
                    for word in [(key >> 64) as u64, *key as u64, *number as u64] {
                        sum = (sum ^ word).wrapping_mul(0x100_0000_01b3);
                    }
                }
                let whole = matches!(alive.standing, Standing::Complete);
                told.insert((stretch.run.0, hour), format!("{} {sum:016x}{}", rows.len(), if whole { "" } else { " not whole" }));
            }
        }
    }
    for ((run, hour), line) in told {
        out.text.push_str(&format!("{run} {hour} {line}\n"));
    }
    Ok(())
}
