use crate::{form::{DEFINE, END, HOUR, Held, Out, PLAIN, RESUME, RUN, Steps}, recorded::{Recorded, Stand}, writers::{self, choose}};
use recorder_derive_framework::framework::{Definitions, Facts, Writers, definitions::{Definition, Form}};
use replay_columnar::{manifest::Status, store::{Store, Value}, unit::Discard};
use replay_data::{rows::{TABLE_COUNT, TableId, TemperatureFacts}, value::EncodeValue as _};
use std::{collections::{BTreeMap, BTreeSet, HashMap}, io, sync::Arc};

pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Random {
        Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    pub fn below(&mut self, end: u64) -> u64 {
        (self.next() >> 11) % end.max(1)
    }

    pub fn one_in(&mut self, of: u64) -> bool {
        self.below(of) == 0
    }
}

pub fn new_store() -> Store {
    let mut store = Store::new(recording_writer::spec::store_kinds(), replay_journal::schema::keeps_last().to_vec());
    store.declare_logs(&replay_data::rows::logs()).unwrap();
    store
}

struct Told {
    birth: i64,
    cells: Vec<Arc<Held>>,
}

fn with_value<R>(held: &Held, store: &mut Store, f: impl FnOnce(&mut Store, Value<'_>) -> R) -> R {
    match held {
        Held::Unrecorded => f(store, Value::Unrecorded),
        Held::Missing => f(store, Value::Missing),
        Held::Number(bits) => f(store, Value::Number(*bits)),
        Held::Text(text) => {
            let id = store.intern(text).unwrap();
            f(store, Value::Text(id))
        }
        Held::List(bytes) => f(store, Value::List(bytes)),
    }
}

const WILD: u64 = 1000;
const EXTREME: u64 = 2000;

struct Noise {
    random: Random,
    on: bool,
    wild: bool,
    extreme: bool,
    conferences: BTreeMap<u128, [i64; 2]>,
    stands: BTreeMap<TableId, (i32, u8)>,
}

impl Noise {
    fn meet(&mut self, store: &mut Store) -> io::Result<()> {
        let table = store.view(TableId::PeaceConferences.index());
        if !matches!(table.status(), Status::Complete) {
            return Ok(());
        }
        let rows: Vec<u128> = table.rows().filter_map(|slot| table.key(slot)).collect();
        self.conferences.retain(|key, _| rows.contains(key));
        for key in rows {
            let Some(mut held) = self.conferences.get(&key).copied() else { continue };
            let slot = store.table(TableId::PeaceConferences.index())?.slot(key).unwrap();
            if held[1] != 0 && self.random.one_in(4) {
                store.table(TableId::PeaceConferences.index())?.delete(slot)?;
                self.conferences.remove(&key);
                continue;
            }
            held[0] += i64::from(self.random.one_in(3));
            held[1] |= i64::from(self.random.one_in(12));
            self.conferences.insert(key, held);
            self.write(store, slot, held)?;
        }
        if self.random.one_in(if self.conferences.is_empty() { 8 } else { 60 }) {
            let key = u128::from(self.random.below(5) + 1);
            if !self.conferences.contains_key(&key) && store.table(TableId::PeaceConferences.index())?.slot(key).is_none() {
                let slot = store.table(TableId::PeaceConferences.index())?.insert(key)?;
                for column in 0..store.view(TableId::PeaceConferences.index()).kinds().len() {
                    store.table(TableId::PeaceConferences.index())?.put_value(slot, column, Value::Unrecorded)?;
                }
                self.conferences.insert(key, [0, 0]);
                self.write(store, slot, [0, 0])?;
            }
        }
        Ok(())
    }

    fn write(&self, store: &mut Store, slot: u32, held: [i64; 2]) -> io::Result<()> {
        let columns = recorder_derive_framework::framework::columns::<replay_data::rows::PeaceConferenceRow, 2>(["current_turn", "finalized"]);
        for (column, value) in columns.into_iter().zip(held) {
            store.table(TableId::PeaceConferences.index())?.put_value(slot, column, Value::Number(value as u64))?;
        }
        Ok(())
    }

    fn step(&mut self, hour: i32, tables: &[TableId]) {
        self.stands.retain(|_, (until, _)| *until > hour);
        if self.on && self.random.one_in(40) {
            let table = tables[self.random.below(tables.len() as u64) as usize];
            let longest = if self.random.one_in(4) { 60 } else { 3 };
            self.stands.insert(table, (hour + 1 + self.random.below(longest) as i32, self.random.below(4) as u8));
        }
    }
}

fn tell(recorded: &mut Recorded, told: &mut [BTreeMap<u32, Told>], store: &mut Store, hour: i32, noise: &mut Noise) -> io::Result<()> {
    for at in 0..recorded.tables.len() {
        let id = recorded.tables[at].id;
        let index = id.index();
        let mut stand = recorded.stand(at, hour);
        let mut read = recorded.tables[at].read(hour);
        match noise.stands.get(&id) {
            Some((_, 0)) => stand = Stand::NotRecorded,
            Some((_, 1)) => stand = Stand::Unavailable(format!("made unavailable around {}", hour / 100).into_bytes()),
            Some((_, 2)) => stand = Stand::Truncated(3),
            Some(_) => read = false,
            None => {}
        }
        let status = match &stand {
            Stand::Complete => Status::Complete,
            Stand::Truncated(missing) => Status::Truncated { missing: *missing },
            Stand::Unavailable(why) => Status::Unavailable { reason: store.intern(why)? },
            Stand::NotRecorded => Status::NotRecorded,
        };
        let sampled = if read { Some(hour) } else { store.view(index).sampled_at() };
        let shown = matches!(stand, Stand::Complete | Stand::Truncated(_));
        let table = &mut recorded.tables[at];
        let changed: BTreeSet<u32> = if !shown {
            BTreeSet::new()
        } else if told[at].is_empty() {
            table.changed.clear();
            (0..table.rows() as u32).collect()
        } else {
            std::mem::take(&mut table.changed)
        };
        let table = &recorded.tables[at];
        store.status(index, status, read, sampled, !changed.is_empty())?;
        let mut gone = Vec::new();
        let mut new = Vec::new();
        let mut edited = Vec::new();
        for ordinal in changed {
            let now = table.birth(ordinal);
            let before = told[at].get(&ordinal).map(|row| row.birth);
            if before.is_some() && before != now {
                gone.push(ordinal);
            }
            match now {
                Some(birth) if before != now => new.push((ordinal, birth)),
                Some(_) => edited.push(ordinal),
                None => {}
            }
        }
        for ordinal in gone {
            told[at].remove(&ordinal);
            let mut changes = store.table(index)?;
            let slot = changes.slot(table.key(ordinal)).expect("a row that was told");
            changes.delete(slot)?;
        }
        for (ordinal, birth) in new {
            let cells = table.cells(ordinal);
            let slot = store.table(index)?.insert(table.key(ordinal))?;
            for (column, held) in cells.iter().enumerate() {
                with_value(held, store, |store, value| store.table(index)?.put_value(slot, column, value))?;
            }
            told[at].insert(ordinal, Told { birth, cells });
        }
        for ordinal in edited {
            let cells = table.cells(ordinal);
            let row = told[at].get_mut(&ordinal).unwrap();
            let slot = store.table(index)?.slot(table.key(ordinal)).expect("a row that was told");
            for (column, held) in cells.iter().enumerate() {
                if row.cells[column] != *held {
                    with_value(held, store, |store, value| store.table(index)?.put_value(slot, column, value))?;
                }
            }
            row.cells = cells;
        }
        if noise.on && shown && !told[at].is_empty() && noise.random.one_in(12) {
            let row = noise.random.below(told[at].len() as u64) as usize;
            let ordinal = *told[at].keys().nth(row).unwrap();
            let slot = store.table(index)?.slot(table.key(ordinal)).unwrap();
            let column = noise.random.below(told[at][&ordinal].cells.len() as u64) as usize;
            let held = Arc::clone(&told[at][&ordinal].cells[column]);
            with_value(&held, store, |store, value| store.table(index)?.put_value(slot, column, value))?;
        }
        if noise.wild && shown && told[at].len() > 1 && noise.random.one_in(9) {
            let pick = |random: &mut Random, told: &BTreeMap<u32, Told>| *told.keys().nth(random.below(told.len() as u64) as usize).unwrap();
            let (into, from) = (pick(&mut noise.random, &told[at]), pick(&mut noise.random, &told[at]));
            let slot = store.table(index)?.slot(table.key(into)).unwrap();
            if noise.random.one_in(10) {
                store.table(index)?.delete(slot)?;
                told[at].remove(&into);
            } else {
                let column = noise.random.below(told[at][&into].cells.len() as u64) as usize;
                let held = Arc::clone(&told[at][&from].cells[column]);
                with_value(&held, store, |store, value| store.table(index)?.put_value(slot, column, value))?;
                told[at].get_mut(&into).unwrap().cells[column] = held;
            }
        }
        if noise.extreme && shown && !told[at].is_empty() && noise.random.one_in(6) {
            let row = noise.random.below(told[at].len() as u64) as usize;
            let ordinal = *told[at].keys().nth(row).unwrap();
            let column = noise.random.below(told[at][&ordinal].cells.len() as u64) as usize;
            let choice = noise.random.below(6) as usize;
            if let Some(held) = crate::recorded::extreme(table.kind(column), choice).filter(|_| matches!(*told[at][&ordinal].cells[column], Held::Number(_))) {
                let slot = store.table(index)?.slot(table.key(ordinal)).unwrap();
                with_value(&held, store, |store, value| store.table(index)?.put_value(slot, column, value))?;
                told[at].get_mut(&ordinal).unwrap().cells[column] = Arc::new(held);
            }
        }
        if noise.on && id == TableId::PeaceConferences {
            noise.meet(store)?;
        }
    }
    Ok(())
}

pub struct Exporter {
    told: BTreeMap<TableId, BTreeSet<u128>>,
    texts: HashMap<Vec<u8>, u32>,
    fresh: Vec<Vec<u8>>,
}

impl Exporter {
    pub fn new() -> Exporter {
        Exporter { told: BTreeMap::new(), texts: HashMap::new(), fresh: Vec::new() }
    }

    pub fn take_fresh(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.fresh)
    }

    fn text(&mut self, text: &[u8]) -> u32 {
        if let Some(&id) = self.texts.get(text) {
            return id;
        }
        let id = self.texts.len() as u32;
        self.texts.insert(text.to_vec(), id);
        self.fresh.push(text.to_vec());
        id
    }

    fn cell(&mut self, out: &mut Out, held: &Held) {
        match held {
            Held::Text(text) => {
                out.u8(3);
                out.u32(self.text(text));
            }
            held => held.put(out),
        }
    }

    pub fn table(&mut self, out: &mut Out, store: &Store, table: TableId, hour: i32) {
        let view = store.view(table.index());
        let log = &store.log().tables[table.index()];
        let columns = view.kinds().len();
        out.u32(table.index() as u32);
        let (kind, number) = match view.status() {
            Status::NotRecorded => (0, 0),
            Status::Complete => (1, 0),
            Status::Truncated { missing } => (2, missing),
            Status::Unavailable { reason } => (3, self.text(store.strings().get(reason).unwrap())),
        };
        out.u8(kind);
        out.u32(number);
        let read = view.sampled_at() == Some(hour);
        out.u8(u8::from(read) | u8::from(view.sampled_at().is_some()) << 1);
        out.i32(view.sampled_at().unwrap_or(0));
        let inserted: Vec<u32> = if log.whole { view.rows().collect() } else { log.inserted.iter().copied().filter(|&slot| view.key(slot).is_some()).collect() };
        let told = self.told.entry(table).or_default();
        let deleted: Vec<u128> = log.deleted.iter().map(|&(_, key)| key).filter(|key| told.remove(key)).collect();
        told.extend(inserted.iter().map(|&slot| view.key(slot).unwrap()));
        out.u32(deleted.len() as u32);
        for key in deleted {
            out.key(key);
        }
        out.u32(inserted.len() as u32);
        for slot in inserted {
            out.key(view.key(slot).unwrap());
            for column in 0..columns {
                self.cell(out, &Held::of(view.value(column, slot), store));
            }
        }
        let written: Vec<(u16, u32)> = if log.whole { Vec::new() } else { log.written_columns().flat_map(|(column, slots)| slots.iter().map(move |&slot| (column, slot))).filter(|&(_, slot)| view.key(slot).is_some()).collect() };
        out.u32(written.len() as u32);
        for (column, slot) in written {
            out.key(view.key(slot).unwrap());
            out.u32(u32::from(column));
            self.cell(out, &Held::of(view.value(usize::from(column), slot), store));
        }
    }
}

pub fn put_definitions(out: &mut Out, definitions: &Definitions, wanted: &[Definition]) {
    let result = |out: &mut Out, value: Result<i64, &str>| match value {
        Ok(value) => {
            out.u8(1);
            out.u64(value as u64);
        }
        Err(why) => {
            out.u8(0);
            out.framed(why.as_bytes());
        }
    };
    out.u32(wanted.len() as u32);
    for definition in wanted {
        match definition {
            Definition::Define(define) => {
                out.u8(1);
                out.framed(define.section.as_bytes());
                out.framed(define.name.as_bytes());
                out.u8(u8::from(matches!(define.form, Form::Fixed5)));
                result(out, definitions.define(define.section, define.name));
            }
            Definition::ProvinceAreas => {
                out.u8(2);
                match definitions.areas() {
                    Ok(areas) => {
                        out.u8(1);
                        out.u32(areas.len() as u32);
                        areas.iter().for_each(|&area| out.u64(area as u64));
                    }
                    Err(why) => {
                        out.u8(0);
                        out.framed(why.as_bytes());
                    }
                }
            }
            Definition::StrategicRegions => {
                out.u8(3);
                match definitions.regions() {
                    Ok(regions) => {
                        out.u8(1);
                        let known: Vec<(u32, u32)> = (0..70_000).filter_map(|province| Some((province, regions.of(province)?))).collect();
                        out.u32(known.len() as u32);
                        known.iter().for_each(|&(province, region)| {
                            out.u32(province);
                            out.u32(region);
                        });
                    }
                    Err(why) => {
                        out.u8(0);
                        out.framed(why.as_bytes());
                    }
                }
            }
            Definition::SubUnitNeeds => {
                out.u8(4);
                match definitions.needs() {
                    Ok(needs) => {
                        out.u8(1);
                        out.u32(needs.needs.len() as u32);
                        for (unit, need) in &needs.needs {
                            out.framed(unit.as_bytes());
                            out.u32(need.len() as u32);
                            for (kind, count) in need {
                                out.framed(kind.as_bytes());
                                out.u64(*count as u64);
                            }
                        }
                        out.u32(needs.dropped.len() as u32);
                        needs.dropped.iter().for_each(|name| out.framed(name.as_bytes()));
                    }
                    Err(why) => {
                        out.u8(0);
                        out.framed(why.as_bytes());
                    }
                }
            }
            Definition::Temperature => {
                out.u8(5);
                match definitions.temperature() {
                    Ok(content) => {
                        out.u8(1);
                        let mut bytes = Vec::new();
                        TemperatureFacts::of(content).encode_value(&mut bytes).unwrap();
                        out.framed(&bytes);
                    }
                    Err(why) => {
                        out.u8(0);
                        out.framed(why.as_bytes());
                    }
                }
            }
        }
    }
}

fn facts_of(path: &str) -> io::Result<Option<(Facts, replay_identity::Identity)>> {
    let file = crate::recorded::open(path)?;
    let (records, _) = replay::campaign::file::read_records(&file)?;
    let Some(session) = records.sessions.last() else { return Ok(None) };
    let Some((_, pack)) = file.fact("session facts").map_err(|why| io::Error::other(why.to_string()))? else { return Ok(None) };
    Ok(Some((Facts::held(Arc::new(pack)), session.identity.clone())))
}

pub fn write(path: &str, run: u32, first: i32, hours: i32, seed: u64, chosen: Option<&str>, case: &str) -> io::Result<Definitions> {
    let begun = std::time::Instant::now();
    let chosen = choose(chosen);
    let kinds = recording_writer::spec::store_kinds();
    let tables: Vec<TableId> = chosen.recorded.iter().copied().collect();
    let mut recorded = Recorded::new(path, run, &tables, &kinds)?;
    eprintln!("recording open after {:?}", begun.elapsed());
    let span = recorded.file.runs().iter().find(|held| held.run.0 == run).map(|held| (held.first, held.through)).expect("the run");
    let first = first.max(span.0);
    let last = first.saturating_add(hours - 1).min(span.1);
    let wanted = writers::uses(&chosen.names);
    let mut before = chosen.before();
    let facts = if wanted.is_empty() && before.wanted().is_empty() { None } else { facts_of(path)? };
    let mut definitions = Definitions::absent("the recording holds no game facts");
    if let Some((facts, identity)) = &facts {
        before.define(writers::read_definitions(facts, identity, &before.wanted()));
        let mut random = Random::new(seed ^ 0x5bd1);
        let lacks = seed % 5 == 4;
        let held: Vec<Definition> = wanted.iter().copied().filter(|_| !lacks || !random.one_in(2)).collect();
        definitions = writers::read_definitions(facts, identity, &held);
    }
    eprintln!("definitions read after {:?}", begun.elapsed());
    let mut steps = Steps::create(case)?;
    let mut refusals: BTreeSet<String> = BTreeSet::new();
    let mut known = 0;
    for definition in &wanted {
        let why = match definition {
            Definition::Define(define) => definitions.define(define.section, define.name).err(),
            other => definitions.reason(other),
        };
        match why {
            Some(why) => drop(refusals.insert(why.to_owned())),
            None => known += 1,
        }
    }
    println!("definitions: {known} known of {}, refusals {refusals:?}", wanted.len());
    let mut head = Out::default();
    head.u32(chosen.names.len() as u32);
    chosen.names.iter().for_each(|name| head.framed(name.as_bytes()));
    put_definitions(&mut head, &definitions, &wanted);
    steps.put(0, &head)?;
    let mut noise = Noise { random: Random::new(seed), on: seed != 0, wild: (WILD..EXTREME).contains(&seed), extreme: seed >= EXTREME, conferences: BTreeMap::new(), stands: BTreeMap::new() };
    let mut store = new_store();
    let mut exporter = Exporter::new();
    let mut told: Vec<BTreeMap<u32, Told>> = Vec::new();
    let mut begins = true;
    let (mut runs, mut resumes, mut branch) = (0, 0, u64::from(run) + 1);
    let (mut packed, mut defines) = (true, 0);
    for hour in first..=last {
        recorded.go(hour)?;
        if hour == first {
            eprintln!("first hour read after {:?}", begun.elapsed());
        }
        if noise.on && noise.random.one_in(700) {
            continue;
        }
        begins |= noise.on && noise.random.one_in(900);
        if begins || store.hour() + 1 != hour {
            begins = false;
            if noise.on && runs > 0 && noise.random.one_in(2) {
                branch += 100;
            }
            store.begin_run(hour);
            before.start_run();
            exporter = Exporter::new();
            told = tables.iter().map(|_| BTreeMap::new()).collect();
            noise.conferences.clear();
            let mut out = Out::default();
            out.u64(branch);
            out.i32(hour);
            steps.put(RUN, &out)?;
            runs += 1;
        }
        if noise.on && !wanted.is_empty() && noise.random.one_in(if packed { 500 } else { 6 }) {
            packed = !packed;
            defines += 1;
            let mut out = Out::default();
            out.u8(u8::from(packed));
            steps.put(DEFINE, &out)?;
        }
        noise.step(hour, &tables);
        store.begin_hour(hour, &[])?;
        tell(&mut recorded, &mut told, &mut store, hour, &mut noise)?;
        store.settle();
        before.hour(branch, hour, store.first_of_run(), &mut store)?;
        store.settle();
        let mut body = Out::default();
        for &table in &chosen.inputs {
            exporter.table(&mut body, &store, table, hour);
        }
        store.end_hour(&mut Discard)?;
        let mut out = Out::default();
        out.i32(hour);
        let fresh = exporter.take_fresh();
        out.u32(fresh.len() as u32);
        fresh.iter().for_each(|text| out.framed(text));
        out.u32(chosen.inputs.len() as u32);
        out.0.extend_from_slice(&body.0);
        steps.put(HOUR, &out)?;
        if noise.on && noise.random.one_in(150) {
            steps.put(RESUME, &Out::default())?;
            resumes += 1;
        }
    }
    steps.put(END, &Out::default())?;
    println!("case: run {run} hours {first} to {last}, {} input tables, {runs} runs, {resumes} resumes, {defines} defines, {} MB", chosen.inputs.len(), steps.bytes / 1_000_000);
    steps.finish()?;
    Ok(definitions)
}

pub fn define(path: &str, out: &str) -> io::Result<()> {
    let Some((facts, identity)) = facts_of(path)? else { return std::fs::write(out, "no facts\n") };
    let wanted = Writers::new(writers::every()).wanted();
    let all = writers::read_definitions(&facts, &identity, &wanted);
    let mut said = String::new();
    for definition in &wanted {
        let told = match definition {
            Definition::Define(define) => {
                let value = all.define(define.section, define.name).map_or_else(|why| format!("refused: {why}"), |value| value.to_string());
                format!("define {} {} {:?}: {value}", define.section, define.name, define.form)
            }
            Definition::ProvinceAreas => match all.areas() {
                Ok(areas) => format!("areas: {} {:016x}", areas.len(), areas.iter().fold(Out::default(), |mut out, &area| { out.u64(area as u64); out }).digest()),
                Err(why) => format!("areas: refused: {why}"),
            },
            Definition::StrategicRegions => match all.regions() {
                Ok(regions) => format!("regions: {:016x}", (0..70_000).fold(Out::default(), |mut out, province| { out.u32(regions.of(province).map_or(u32::MAX, |region| region)); out }).digest()),
                Err(why) => format!("regions: refused: {why}"),
            },
            Definition::SubUnitNeeds => match all.needs() {
                Ok(needs) => {
                    let mut lines = String::new();
                    for (unit, need) in &needs.needs {
                        lines += &format!("\n  {unit}: {}", need.iter().map(|(kind, count)| format!("{kind}={count}")).collect::<Vec<_>>().join(" "));
                    }
                    format!("needs: {} dropped {}{lines}", needs.needs.len(), needs.dropped.join(" "))
                }
                Err(why) => format!("needs: refused: {why}"),
            },
            Definition::Temperature => match all.temperature() {
                Ok(content) => {
                    let mut out = Out::default();
                    for province in &content.provinces {
                        out.u8(u8::from(province.active));
                        province.neighbours.iter().for_each(|&one| out.u32(one));
                        out.u32(province.region.unwrap_or(u32::MAX));
                        match &province.terrain {
                            Ok(terrain) => out.i32(terrain.unwrap_or(-1)),
                            Err(why) => out.framed(why.as_bytes()),
                        }
                    }
                    for (region, periods) in &content.periods {
                        out.u32(*region);
                        match periods {
                            Ok(periods) => periods.iter().for_each(|period| {
                                for value in [i64::from(period.start), i64::from(period.end), period.minimum, period.maximum] {
                                    out.u64(value as u64);
                                }
                            }),
                            Err(why) => out.framed(why.as_bytes()),
                        }
                    }
                    let settings = &content.settings;
                    for value in [settings.variation, settings.max_change, settings.smoothing, settings.change_smoothing, i64::from(settings.provinces_per_update)] {
                        out.u64(value as u64);
                    }
                    settings.terrain.iter().for_each(|terrain| {
                        out.i32(terrain.terrain);
                        out.u64(terrain.value as u64);
                    });
                    format!("temperature: {} {:016x}", content.provinces.len(), out.digest())
                }
                Err(why) => format!("temperature: refused: {why}"),
            },
        };
        said += &format!("{told}\n");
    }
    std::fs::write(out, said)
}

const _: () = assert!(TABLE_COUNT < PLAIN as usize);
