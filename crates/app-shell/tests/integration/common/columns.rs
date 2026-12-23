use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use app_details::native::{Native, campaign};
use dashboard_base::test_fixtures::{CAMPAIGN, fixture_loads_with};
use dashboard_engine::live::{Ask, Generation, Live, Refusal, UNREADABLE};
use dashboard_engine::on_reader::{Way, way};
use dataset::{Instance, Registration};
use replay_data::codec::Decoder;
use replay_data::kit::rows::{Field, Kind, List};
use replay_data::rows::{Recorded, TableId, TableRows, VariantDefinitionRow, VariantDesignState, VariantStatEntry, VariantStatsRow, sample_extended_table};
use replay_frame::frame::{DecodedFrame, TableView};

const IDS: [u32; 2] = [701, 801];
const SLOTS: [u32; 2] = [7, 8];
const NAMES: [&[u8]; 3] = [b"ZZA", b"ZZB", b"ZZC"];
const SAMPLES: usize = 24;
const HOURS_EACH: i32 = 4;
const STILL_ROWS: u32 = 200;
const LONG: [TableId; 2] = [TableId::VariantDefinitions, TableId::VariantStats];
const FLAGS: [u32; 2] = [0x7fff_ffff, 0x40];
const KEPT_CONTENT: [TableId; 9] = [
    TableId::Clock,
    TableId::Campaign,
    TableId::Countries,
    TableId::CountryLinks,
    TableId::CountryAppearance,
    TableId::Politics,
    TableId::PoliticalParties,
    TableId::LocalPlayer,
    TableId::SliceReads,
];
const KEPT_VALUES: [TableId; 4] = [TableId::Clock, TableId::Campaign, TableId::LocalPlayer, TableId::SliceReads];

type Wire = Vec<Option<Vec<u8>>>;

#[derive(Default)]
pub struct Found {
    pub columns: BTreeSet<String>,
    pub asked: usize,
    pub moved: BTreeSet<(&'static str, String)>,
    pub still: BTreeSet<(&'static str, String)>,
    pub wrong: Vec<String>,
    pub stopped: BTreeSet<String>,
}

pub struct Step {
    pub before: i32,
    pub after: i32,
    changed: Vec<(TableId, &'static str)>,
}

struct Content {
    table: TableId,
    keys: Vec<u128>,
    wires: Vec<Wire>,
    still: BTreeSet<u128>,
}

fn written(field: Field<'_>) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    field.encode(&mut bytes).ok().map(|()| bytes)
}

fn wires(rows: &TableRows) -> Vec<Wire> {
    let fields = rows.table().schema().len();
    rows.iter()
        .map(|row| {
            let mut wire = vec![None; fields];
            row.visit_wire(&mut |field, value| {
                wire[field] = written(value);
                Ok(())
            })
            .expect("a sample row is read");
            wire
        })
        .collect()
}

fn numbered(kind: Kind, number: u32) -> Option<Vec<u8>> {
    let small = u8::try_from(number).ok();
    written(match kind {
        Kind::U8 => Field::U8(small?),
        Kind::I8 => Field::I8(i8::try_from(number).ok()?),
        Kind::Bool => Field::Bool(small? != 0),
        Kind::U16 => Field::U16(u16::try_from(number).ok()?),
        Kind::I16 => Field::I16(i16::try_from(number).ok()?),
        Kind::U32 => Field::U32(number),
        Kind::I32 => Field::I32(i32::try_from(number).ok()?),
        Kind::U64 => Field::U64(u64::from(number)),
        Kind::I64 => Field::I64(i64::from(number)),
        Kind::OptionalU32 => Field::OptionalU32(Some(number)),
        Kind::OptionalI32 => Field::OptionalI32(Some(i32::try_from(number).ok()?)),
        Kind::OptionalU64 => Field::OptionalU64(Some(u64::from(number))),
        Kind::OptionalI64 => Field::OptionalI64(Some(i64::from(number))),
        Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque => return None,
    })
}

fn values(table: TableId, field: usize, row: usize) -> Vec<Vec<u8>> {
    let kind = table.schema()[field];
    let name = table.field_name(field).unwrap_or_default();
    let ids = if name.contains("slot") {
        SLOTS
    } else if name.contains("flags") {
        FLAGS
    } else {
        IDS
    };
    let turn = |count: usize| (0..count).map(move |at| (row + at) % count);
    match kind {
        Kind::Bytes => turn(NAMES.len()).filter_map(|at| written(Field::Bytes(NAMES[at]))).collect(),
        Kind::U32List => turn(IDS.len()).filter_map(|at| written(Field::U32List(List::Native(&IDS[at..=at])))).collect(),
        Kind::U64List => turn(IDS.len()).filter_map(|at| written(Field::U64List(List::Native(&[u64::from(IDS[at])])))).collect(),
        Kind::Opaque => Vec::new(),
        _ => turn(ids.len()).map(|at| ids[at]).chain([1, 0, 2]).filter_map(|number| numbered(kind, number)).collect(),
    }
}

fn keys(table: TableId) -> Vec<u128> {
    let bits = table.key_bits();
    let lanes = |id: u32, count: u32| (0..count).fold(0u128, |key, lane| key | u128::from(id) << (32 * lane));
    let mut keys: BTreeSet<u128> = IDS.iter().flat_map(|&id| (1..=bits.div_ceil(32).max(1)).map(move |count| lanes(id, count))).filter(|&key| bits >= 128 || key >> bits == 0).collect();
    if bits > 32 {
        keys.extend(IDS.iter().zip(SLOTS).map(|(&id, slot)| lanes(id, bits.div_ceil(32) - 1) | u128::from(slot) << (32 * (bits.div_ceil(32) - 1))).filter(|&key| bits >= 128 || key >> bits == 0));
    } else {
        keys.extend(SLOTS.map(u128::from).into_iter().filter(|&key| key >> bits == 0));
    }
    for tick in 0..2 {
        keys.extend(sample_extended_table(table, tick).iter().flat_map(|rows| rows.iter().map(|row| row.key()).collect::<Vec<_>>()));
    }
    keys.into_iter().collect()
}

impl Content {
    fn rows(&self, wires: &[Wire]) -> Option<TableRows> {
        let schema = self.table.schema();
        let rows = self
            .table
            .rows_from_wire(&self.keys, &mut |row, field| match &wires[row][field] {
                Some(bytes) => schema[field].decode(&mut Decoder::new(bytes)),
                None => Ok(Field::NotRecorded),
            })
            .ok()?;
        (rows.validate_keys().is_ok() && rows.encode_rows(&mut Vec::new()).is_ok() && rows.iter().map(|row| row.key()).eq(self.keys.iter().copied())).then_some(rows)
    }

    fn fits(table: TableId, key: u128, wire: &Wire) -> bool {
        Self { table, keys: vec![key], wires: Vec::new(), still: BTreeSet::new() }.rows(std::slice::from_ref(wire)).is_some()
    }

    fn of(rows: &TableRows) -> Self {
        Self { table: rows.table(), keys: rows.iter().map(|row| row.key()).collect(), wires: wires(rows), still: BTreeSet::new() }
    }

    fn linked(table: TableId, samples: &[Wire]) -> Option<Self> {
        let (mut kept, mut wires) = (Vec::new(), Vec::new());
        for key in keys(table) {
            let Some(mut wire) = samples.iter().find(|wire| Self::fits(table, key, wire)).cloned() else { continue };
            for field in 0..table.schema().len() {
                for value in values(table, field, kept.len()) {
                    let was = wire[field].replace(value);
                    if was.is_some() && Self::fits(table, key, &wire) {
                        break;
                    }
                    wire[field] = was;
                }
            }
            kept.push(key);
            wires.push(wire);
        }
        let mut rows: BTreeMap<u128, Wire> = kept.into_iter().zip(wires).collect();
        let still = Self::still(table, &rows);
        let still_keys = still.keys().copied().collect();
        rows.extend(still);
        let content = Self { table, keys: rows.keys().copied().collect(), wires: rows.into_values().collect(), still: still_keys };
        content.rows(&content.wires).map(|_| content)
    }

    fn still(table: TableId, rows: &BTreeMap<u128, Wire>) -> BTreeMap<u128, Wire> {
        if !LONG.contains(&table) {
            return BTreeMap::new();
        }
        let bits = table.key_bits();
        let lanes = bits.div_ceil(32).max(1) - 1;
        let country = (0..lanes).fold(0u128, |key, lane| key | u128::from(IDS[0]) << (32 * (lane + 1)));
        let Some(wire) = rows.get(&(country | u128::from(IDS[0]))) else { return BTreeMap::new() };
        (0..STILL_ROWS)
            .map(|row| country | u128::from(1000 + row))
            .filter(|&key| (bits >= 128 || key >> bits == 0) && !rows.contains_key(&key) && Self::fits(table, key, wire))
            .map(|key| (key, wire.clone()))
            .collect()
    }

    fn changed(&self, field: usize, samples: &[Wire]) -> Option<TableRows> {
        let mut wires = self.wires.clone();
        let mut any = false;
        for (at, (wire, &key)) in wires.iter_mut().zip(&self.keys).enumerate().filter(|(_, (_, key))| !self.still.contains(key)) {
            let was = wire[field].clone();
            let others = samples.iter().filter_map(|sample| sample[field].clone());
            for value in values(self.table, field, at).into_iter().chain(others) {
                if Some(&value) == was.as_ref() {
                    continue;
                }
                wire[field] = Some(value);
                if Self::fits(self.table, key, wire) {
                    any = true;
                    break;
                }
                wire[field].clone_from(&was);
            }
        }
        any.then(|| self.rows(&wires)).flatten()
    }
}

fn designs() -> [TableRows; 2] {
    let stats = VariantStatsRow::cache_stats_for(VariantStatsRow::BASE_STAT_COUNT).map(|index| VariantStatEntry { index, value: 100_000 }).collect();
    [Vec::new(), stats].map(|stat_cache| TableRows::VariantDefinitions(vec![VariantDefinitionRow { design: Recorded::Value(Arc::new(VariantDesignState { stat_cache, ..Default::default() })), version: Recorded::Value(1), ..Default::default() }]))
}

fn samples(table: TableId) -> Vec<Wire> {
    let own = if table == TableId::VariantDefinitions { designs().iter().flat_map(wires).collect() } else { Vec::new() };
    own.into_iter().chain((1..SAMPLES).filter_map(|tick| sample_extended_table(table, tick)).flat_map(|rows| wires(&rows))).collect()
}

fn slots(columns: &BTreeMap<(TableId, usize), BTreeSet<&'static str>>) -> Vec<Vec<(TableId, usize)>> {
    let mut slots: Vec<(Vec<(TableId, usize)>, BTreeSet<&'static str>)> = Vec::new();
    for (&column, readers) in columns {
        match slots.iter_mut().find(|(_, taken)| taken.is_disjoint(readers)) {
            Some((held, taken)) => {
                held.push(column);
                taken.extend(readers);
            }
            None => slots.push((vec![column], readers.clone())),
        }
    }
    slots.into_iter().map(|(held, _)| held).collect()
}

pub fn recording(path: &Path, registrations: &[Registration]) -> Vec<Step> {
    let first = RefCell::new(None);
    let scratch = path.with_extension("first");
    fixture_loads_with(&scratch, CAMPAIGN, &[(0..1, 0)], &|_, frame| {
        *first.borrow_mut() = Some(frame.tables.clone());
    });
    let _ = std::fs::remove_file(&scratch);
    let given = first.into_inner().expect("the first hour is given");
    let mut contents = BTreeMap::new();
    for table in TableId::ALL.into_iter().filter(|table| !table.retired() && !table.is_derived()) {
        let samples = samples(table);
        let content = match &*given[table.index()] {
            TableView::Complete(rows) if KEPT_CONTENT.contains(&table) => Some(Content::of(rows)),
            _ if KEPT_VALUES.contains(&table) => None,
            _ => Content::linked(table, &samples),
        };
        if let Some(content) = content {
            contents.insert(table, (content, samples));
        }
    }
    let mut columns: BTreeMap<(TableId, usize), BTreeSet<&'static str>> = BTreeMap::new();
    for registration in registrations {
        for input in registration.inputs().iter().filter(|input| contents.contains_key(&input.table) && !KEPT_VALUES.contains(&input.table)) {
            for name in input.columns {
                columns.entry((input.table, dataset::fold::column(input.table, name))).or_default().insert(registration.name());
            }
        }
    }
    let mut steps = Vec::new();
    let mut shown: BTreeMap<i32, Vec<(TableId, TableRows)>> = BTreeMap::new();
    let slots = slots(&columns);
    for (slot, held) in (0i32..).zip(&slots) {
        let first = slot * HOURS_EACH;
        let mut changed = Vec::new();
        for &(table, field) in held {
            let (content, samples) = &contents[&table];
            let Some(rows) = content.changed(field, samples) else { continue };
            shown.entry(slot).or_default().push((table, rows));
            changed.push((table, table.field_name(field).expect("a declared column is named")));
        }
        steps.push(Step { before: first + 1, after: first + 3, changed });
    }
    let base: Vec<(TableId, TableRows)> = contents.iter().filter_map(|(&table, (content, _))| Some((table, content.rows(&content.wires)?))).collect();
    let hours = i32::try_from(slots.len()).expect("a slot count") * HOURS_EACH;
    fixture_loads_with(path, CAMPAIGN, &[(0..hours, 0)], &|hour, frame: &mut DecodedFrame| {
        let mut put = |table: TableId, rows: &TableRows| {
            frame.tables[table.index()] = TableView::Complete(rows.clone()).into();
            frame.metrics.table_ns[table.index()] = 1;
        };
        for (table, rows) in &base {
            if *table != TableId::Clock {
                put(*table, rows);
            }
        }
        if hour % HOURS_EACH >= HOURS_EACH / 2 {
            for (table, rows) in shown.get(&(hour / HOURS_EACH)).into_iter().flatten() {
                put(*table, rows);
            }
        }
    });
    steps
}

fn shortened(answer: &impl std::fmt::Debug) -> String {
    format!("{answer:?}").chars().take(600).collect()
}

fn answer(live: &Live, instance: &Instance, hour: i32) -> Result<impl PartialEq + std::fmt::Debug + use<>, Refusal> {
    live.answer(&[Ask { instance: instance.clone(), at: live.at(hour) }], &Generation::default()).remove(0).map(|answer| (answer.state.table.clone(), answer.state.missing.clone(), answer.state.population.clone()))
}

fn asked(live: &Live, registration: Registration, steps: &[Step], found: &mut Found) {
    let name = registration.name();
    let derived = registration.inputs().iter().any(|input| input.table.is_derived());
    let read: Vec<(&Step, Vec<String>)> = steps
        .iter()
        .map(|step| (step, step.changed.iter().filter(|(table, column)| registration.inputs().iter().any(|input| input.table == *table && input.columns.contains(column))).map(|(table, column)| format!("{table:?}.{column}")).collect()))
        .filter(|(_, own): &(&Step, Vec<String>)| derived || !own.is_empty())
        .collect();
    found.still.extend(read.iter().flat_map(|(_, own)| own).map(|column| (name, column.clone())));
    let one_country = catalogue::read_by_rows(name).then_some("ZZA#");
    for instance in recorder_forms::instances(registration.descriptor()).into_iter().flat_map(|whole| one_country.map(|rows| whole.clone().only(rows)).into_iter().chain([whole])) {
        let kept = live.apart();
        for (step, own) in &read {
            found.asked += 1;
            let mut before = None;
            for hour in [step.before, step.after] {
                let (held, new) = (answer(&kept, &instance, hour), answer(&live.apart(), &instance, hour));
                if let Err(Refusal::Refused { name: UNREADABLE, detail }) = &new {
                    found.stopped.insert(format!("{instance}: {detail}"));
                }
                if held != new {
                    let changed: Vec<String> = step.changed.iter().map(|(table, column)| format!("{table:?}.{column}")).collect();
                    found.wrong.push(format!("{instance} at hour {hour}, after {} changed\n  kept {}\n  new  {}", if own.is_empty() { &changed } else { own }.join(", "), shortened(&held), shortened(&new)));
                }
                if before.is_some_and(|before| before != new) {
                    found.moved.extend(own.iter().map(|column| (name, column.clone())));
                }
                before = Some(new);
            }
        }
    }
}

pub fn check(folder: &Path) -> Found {
    let path = folder.join("columns.battleplan");
    let registrations: Vec<Registration> = catalogue::datasets().filter(|&registration| matches!(way(registration), Ok(Way::Rows))).collect();
    let steps = recording(&path, &registrations);
    let opened = Native::open_immediate_in(&path, campaign(&path).expect("a campaign"), &app_state::session::Joins::new(), Some(&folder.join("form-cache"))).expect("the recording opens");
    let live = opened.native.live(opened.recording.branches[0].id).expect("a live reader");
    let next = std::sync::atomic::AtomicUsize::new(0);
    let parts: Vec<Found> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..std::thread::available_parallelism().map_or(1, usize::from))
            .map(|_| {
                scope.spawn(|| {
                    opened.native.scoped(|| {
                        let mut found = Found::default();
                        while let Some(&registration) = registrations.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                            asked(&live, registration, &steps, &mut found);
                        }
                        found
                    })
                })
            })
            .collect();
        workers.into_iter().map(|worker| worker.join().expect("a dataset is checked")).collect()
    });
    let mut all = Found { columns: steps.iter().flat_map(|step| &step.changed).map(|(table, column)| format!("{table:?}.{column}")).collect(), ..Found::default() };
    for part in parts {
        all.asked += part.asked;
        all.moved.extend(part.moved);
        all.still.extend(part.still);
        all.wrong.extend(part.wrong);
        all.stopped.extend(part.stopped);
    }
    all.still = all.still.difference(&all.moved).cloned().collect();
    all
}
