use crate::{cases::new_store, form::{DEFINE, END, HOUR, Held, In, Out, RESUME, RUN, StepsIn}, writers::{named, uses}};
use recorder_derive_framework::framework::{Definitions, Writers, definitions::Definition};
use replay_columnar::{manifest::Status, store::{Store, StringSource, Value}, unit::Discard};
use replay_data::rows::TableId;
use std::{collections::{BTreeMap, HashMap}, fmt::Write as _, io};

struct Texts(HashMap<u32, Vec<u8>>);

impl StringSource for Texts {
    fn text(&mut self, id: u32) -> io::Result<Option<Vec<u8>>> {
        Ok(self.0.get(&id).cloned())
    }
}

struct Show {
    table: Option<TableId>,
    from: i32,
    to: i32,
}

fn definitions(head: &mut In<'_>, wanted: &[Definition]) -> Definitions {
    let mut own = Definitions::absent("no registered writer declares it");
    let count = head.u32();
    assert_eq!(count as usize, wanted.len());
    for definition in wanted {
        assert_eq!(head.u8(), 1, "{definition}");
        let Definition::Define(define) = definition else { panic!("{definition}") };
        assert_eq!((head.framed(), head.framed()), (define.section.as_bytes(), define.name.as_bytes()));
        head.u8();
        let value = if head.u8() == 1 { Ok(head.u64() as i64) } else { Err(String::from_utf8_lossy(head.framed()).into_owned()) };
        own = own.with_define(*define, value);
    }
    own
}

fn apply(body: &mut In<'_>, store: &mut Store) -> io::Result<()> {
    for _ in 0..body.u32() {
        let table = body.u32() as usize;
        let status = body.status();
        let (flags, sampled) = (body.u8(), body.i32());
        let deleted: Vec<u128> = (0..body.u32()).map(|_| body.key()).collect();
        let columns = store.kinds(table).len();
        let inserted = body.u32();
        let mut rows = Vec::new();
        for _ in 0..inserted {
            let key = body.key();
            rows.push((key, (0..columns).map(|_| body.value()).collect::<Vec<Value<'_>>>()));
        }
        let written: Vec<(u128, usize, Value<'_>)> = (0..body.u32()).map(|_| (body.key(), body.u32() as usize, body.value())).collect();
        store.status(table, status, flags & 1 != 0, (flags & 2 != 0).then_some(sampled), !(deleted.is_empty() && rows.is_empty() && written.is_empty()))?;
        let mut changes = store.table(table)?;
        for key in deleted {
            let slot = changes.slot(key).expect("a row to delete");
            changes.delete(slot)?;
        }
        for (key, cells) in rows {
            let slot = changes.insert(key)?;
            for (column, value) in cells.into_iter().enumerate() {
                changes.put_value(slot, column, value)?;
            }
        }
        for (key, column, value) in written {
            let slot = changes.slot(key).expect("a row to write");
            changes.put_value(slot, column, value)?;
        }
    }
    Ok(())
}

fn status(store: &Store, table: TableId) -> String {
    match store.view(table.index()).status() {
        Status::NotRecorded => "not-recorded".to_owned(),
        Status::Complete => "complete".to_owned(),
        Status::Truncated { missing } => format!("truncated:{missing}"),
        Status::Unavailable { reason } => format!("unavailable:{}", String::from_utf8_lossy(store.strings().get(reason).unwrap_or_default())),
    }
}

fn told(store: &Store, table: TableId, hour: i32, whole: bool, show: bool, out: &mut String) {
    let view = store.view(table.index());
    let log = &store.log().tables[table.index()];
    let columns = view.kinds().len();
    let logged = view.is_log();
    let by_key = |slots: Vec<u32>| {
        let mut keyed: Vec<(u128, u32)> = slots.into_iter().map(|slot| (view.key(slot).unwrap(), slot)).collect();
        if !logged {
            keyed.sort_unstable();
        }
        keyed
    };
    let (mut bytes, mut lines) = (Out::default(), String::new());
    let inserted = by_key(if whole || log.whole || logged { view.rows().collect() } else { log.inserted.clone() });
    for &(key, slot) in &inserted {
        bytes.key(key);
        let cells: Vec<Held> = (0..columns).map(|column| Held::of(view.value(column, slot), store)).collect();
        cells.iter().for_each(|cell| cell.put(&mut bytes));
        if show {
            writeln!(lines, "  + {key:x} {}", cells.iter().map(Held::shown).collect::<Vec<_>>().join(" ")).unwrap();
        }
    }
    let (mut deleted, mut written) = (Vec::new(), Vec::new());
    if !whole {
        deleted = log.deleted.iter().map(|&(_, key)| key).collect();
        deleted.sort_unstable();
        for key in &deleted {
            bytes.key(*key);
            if show {
                writeln!(lines, "  - {key:x}").unwrap();
            }
        }
        if !log.whole {
            written = log.written_columns().flat_map(|(column, slots)| slots.iter().map(move |&slot| (slot, column))).filter_map(|(slot, column)| Some((view.key(slot)?, column, slot))).collect();
            written.sort_unstable();
        }
        for &(key, column, slot) in &written {
            bytes.key(key);
            bytes.u32(u32::from(column));
            let cell = Held::of(view.value(usize::from(column), slot), store);
            cell.put(&mut bytes);
            if show {
                writeln!(lines, "  ~ {key:x} {column} {}", cell.shown()).unwrap();
            }
        }
        for run in &log.forgotten {
            bytes.u64(run.start);
            bytes.u64(run.end);
            if show {
                writeln!(lines, "  x {} {}", run.start, run.end).unwrap();
            }
        }
        if logged && log.appended != 0 {
            bytes.u64(log.appended_from);
        }
    }
    let age = view.sampled_at().map_or("never".to_owned(), |sampled| (hour - sampled).to_string());
    writeln!(out, "{}{hour} {table:?} {} {age} +{} -{} ~{} x{} {:016x}", if whole { "all " } else { "" }, status(store, table), inserted.len(), deleted.len(), written.len(), log.forgotten.len(), bytes.digest()).unwrap();
    out.push_str(&lines);
}

fn written(store: &Store, table: TableId, column: usize, value: Value<'_>) -> String {
    let name = table.field_name(column).unwrap();
    let cell = match Held::of(value, store) {
        Held::Unrecorded => "?".to_owned(),
        Held::Missing => "-".to_owned(),
        Held::Number(bits) => (bits as i64).to_string(),
        Held::Text(text) => format!("\"{}\"", String::from_utf8_lossy(&text)),
        Held::List(bytes) => format!("[{}]", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" ")),
    };
    format!(" {name}={cell}")
}

fn told_in_words(store: &Store, table: TableId, hour: i32, out: &mut String) {
    let view = store.view(table.index());
    let log = &store.log().tables[table.index()];
    let columns = view.kinds().len();
    writeln!(out, "{hour} {table:?} {}", status(store, table)).unwrap();
    let mut new: Vec<(u128, u32)> = if log.whole || view.is_log() { view.rows().collect() } else { log.inserted.clone() }.into_iter().map(|slot| (view.key(slot).unwrap(), slot)).collect();
    new.sort_unstable();
    for (key, slot) in new {
        writeln!(out, "  + {key:x}{}", (0..columns).map(|column| written(store, table, column, view.value(column, slot))).collect::<String>()).unwrap();
    }
    let mut changed: BTreeMap<u128, String> = BTreeMap::new();
    for (column, slots) in log.written_columns().filter(|_| !log.whole) {
        for &slot in slots {
            *changed.entry(view.key(slot).unwrap()).or_default() += &written(store, table, usize::from(column), view.value(usize::from(column), slot));
        }
    }
    for (key, cells) in changed {
        writeln!(out, "  ~ {key:x}{cells}").unwrap();
    }
    let mut gone: Vec<u128> = log.deleted.iter().map(|&(_, key)| key).collect();
    gone.sort_unstable();
    for key in gone {
        writeln!(out, "  - {key:x}").unwrap();
    }
    for run in &log.forgotten {
        writeln!(out, "  x {} {}", run.start, run.end).unwrap();
    }
}

fn resumed(store: &Store, texts: &mut HashMap<u32, Vec<u8>>) -> Store {
    let mut named = |id: u32| {
        if let Some(text) = store.strings().get(id) {
            texts.insert(id, text.to_vec());
        }
    };
    for (table, _) in store.tables().iter().enumerate() {
        let view = store.view(table);
        if let Status::Unavailable { reason } = view.status() {
            named(reason);
        }
        for slot in view.rows() {
            for column in 0..view.kinds().len() {
                if let Some(id) = view.text(column, slot) {
                    named(id);
                }
            }
        }
    }
    (0..store.strings().next()).for_each(&mut named);
    let mut new = new_store();
    new.begin_run(store.hour().wrapping_sub(1));
    new.read_strings_from(Box::new(Texts(texts.clone())));
    new.resume(store.tables().to_vec(), store.strings().next()).expect("the tables of the run");
    new
}

pub fn write(case: &str, path: &str, show: Option<&str>, times: Option<&str>, words: bool, known: Option<Definitions>) -> io::Result<()> {
    let show = show.map(|asked| {
        let words: Vec<&str> = asked.split(':').collect();
        Show { table: TableId::ALL.into_iter().find(|table| format!("{table:?}") == words[0]), from: words[1].parse().unwrap(), to: words[2].parse().unwrap() }
    });
    let mut steps = StepsIn::open(case)?;
    let mut body = Vec::new();
    steps.next(&mut body)?;
    let mut head = In(&body);
    let names: Vec<String> = (0..head.u32()).map(|_| String::from_utf8(head.framed().to_vec()).unwrap()).collect();
    let defined = known.unwrap_or_else(|| definitions(&mut head, &uses(&names)));
    let make = |packed: bool| -> Writers {
        let mut writers = named(&names);
        if packed {
            writers.define(defined.clone());
        }
        writers
    };
    let mut packed = true;
    let mut writers = make(packed);
    let tables: Vec<TableId> = writers.tables().into_iter().map(|index| TableId::ALL[index]).collect();
    let mut store = new_store();
    let mut out = String::new();
    let (mut branch, mut failed, mut hours) = (0, false, 0_u64);
    let mut last: HashMap<TableId, String> = HashMap::new();
    let mut took = writers.spent().iter().map(|(name, _)| format!("{name} ")).collect::<String>();
    let mut texts: HashMap<u32, Vec<u8>> = HashMap::new();
    loop {
        match steps.next(&mut body)? {
            RUN => {
                let mut body = In(&body);
                branch = body.u64();
                store.begin_run(body.i32());
                writers.start_run();
                texts.clear();
                failed = false;
                last.clear();
            }
            DEFINE => {
                packed = body[0] != 0;
                writers.define(if packed { defined.clone() } else { Definitions::unpacked() });
            }
            HOUR if !failed => {
                let mut body = In(&body);
                let hour = body.i32();
                let texts: Vec<&[u8]> = (0..body.u32()).map(|_| body.framed()).collect();
                store.begin_hour(hour, &texts)?;
                apply(&mut body, &mut store)?;
                store.settle();
                hours += 1;
                let before = writers.spent();
                let ended = writers.hour(branch, hour, store.first_of_run(), &mut store);
                write!(took, "\n{hour}").unwrap();
                for (now, before) in writers.spent().iter().zip(&before) {
                    write!(took, " {}", now.1 - before.1).unwrap();
                }
                if let Err(error) = ended {
                    writeln!(out, "{hour} FAILED {error}").unwrap();
                    failed = true;
                    continue;
                }
                store.settle();
                for &table in &tables {
                    let shown = show.as_ref().is_some_and(|show| show.table == Some(table) && show.from <= hour && hour <= show.to);
                    let log = &store.log().tables[table.index()];
                    let view = store.view(table.index());
                    let stands = format!("{} {:?}", status(&store, table), view.sampled_at().map(|sampled| hour - sampled));
                    if words {
                        if log.present || last.get(&table) != Some(&status(&store, table)) {
                            told_in_words(&store, table, hour, &mut out);
                        }
                        last.insert(table, status(&store, table));
                        continue;
                    }
                    if log.present || last.get(&table) != Some(&stands) {
                        told(&store, table, hour, false, shown, &mut out);
                    }
                    last.insert(table, stands);
                    if hours % 500 == 0 && !view.is_log() {
                        told(&store, table, hour, true, shown, &mut out);
                    }
                }
                if !words && hours % 100 == 0 || show.as_ref().is_some_and(|show| show.table.is_none() && show.from <= hour && hour <= show.to) {
                    saved(&writers, hour, &mut out)?;
                }
                store.end_hour(&mut Discard)?;
            }
            HOUR => {}
            RESUME if !failed => {
                let bytes = writers.save()?;
                if words {
                    writeln!(out, "{} saved {} {:016x}", store.hour(), bytes.len(), Out(bytes.clone()).digest()).unwrap();
                } else {
                    saved(&writers, store.hour(), &mut out)?;
                    damaged(&|| make(packed), &bytes, store.hour(), &mut out);
                }
                let hour = store.hour();
                store.thaw_all();
                store = resumed(&store, &mut texts);
                writers = make(packed);
                writers.start_run();
                writers.load(&bytes, &mut store)?;
                writers.prime(&store, branch, hour);
            }
            RESUME => {}
            END => break,
            other => return Err(io::Error::other(format!("step {other}"))),
        }
    }
    println!("rust: {hours} hours, {} lines", out.lines().count());
    if let Some(times) = times {
        std::fs::write(times, took)?;
    }
    std::fs::write(path, out)
}

fn damaged(make: &dyn Fn() -> Writers, saved: &[u8], hour: i32, out: &mut String) {
    let mut random = u64::from(hour as u32).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    for number in 0..400 {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        let mut bytes = saved.to_vec();
        let place = ((random >> 8) % bytes.len() as u64) as usize;
        bytes[place] = if number % 4 == 0 { bytes[place] ^ 0x80 } else { random as u8 };
        let mut writers = make();
        writers.start_run();
        let mut store = new_store();
        store.begin_run(hour);
        let told = writers.load(&bytes, &mut store).map_or_else(|why| why.to_string(), |()| "taken".to_owned());
        writeln!(out, "{hour} damaged{number} {place} {told}").unwrap();
    }
}

fn saved(writers: &Writers, hour: i32, out: &mut String) -> io::Result<()> {
    let bytes = Out(writers.save()?);
    writeln!(out, "{hour} saved {} {:016x}", bytes.0.len(), bytes.digest()).unwrap();
    writeln!(out, "{hour} blobs {}", writers.blob_sizes()?.iter().map(|(name, size)| format!("{name}={size}")).collect::<Vec<_>>().join(" ")).unwrap();
    Ok(())
}
