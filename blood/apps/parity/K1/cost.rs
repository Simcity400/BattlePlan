use crate::Draws;
use collector_hooks::{dirty_set::DirtySet, watch_registry::WatchRegistry};
use collector_primitives::shared_lane::SharedLane;
use collector_projection::projection::{Projection, ProjectionScratch, ledger_table, scalar_table};
use collector_projection::table_conversion::unavailable;
use collector_raw::raw::{RawLog, Recorded};
use engine_native_memory::{Memory, memory::LiveMemory, walk::Outcome};
use replay_data::land::{DivisionRow, ProvinceSupplyRow};
use replay_data::rows::{TableId, TableRows, tables};
use replay_frame::frame::{BaselineRetention, FrameEncoder, FrameInput, Metrics, TableInput};
use std::{error::Error, fmt::Write as _, hint::black_box, time::Instant};

struct Report { text: String }
impl Report {
    fn say(&mut self, name: &str, units: usize, mut all: Vec<u64>) {
        let first = all[0];
        all.sort_unstable();
        writeln!(self.text, "{name}\t{:.3}\t{:.3}", all[all.len() / 2] as f64 / units as f64, first as f64 / units as f64).unwrap();
    }
}
fn took(work: impl FnOnce()) -> u64 {
    let begun = Instant::now();
    work();
    begun.elapsed().as_nanos() as u64
}

const TOUCHES: usize = 10_000;
const ROUNDS: usize = 41;

fn hooks(report: &mut Report) {
    for count in [1_000_usize, 20_000, 200_000] {
        let address = |one: usize| 0x1_4000_0000_usize + one * 0x90;
        let registry = WatchRegistry::marking();
        registry.offer(count);
        registry.boundary(false);
        registry.set_enabled(true);
        let mut held: Vec<(u64, u64)> = (0..count).map(|one| registry.sequence(address(one)).unwrap()).collect();
        let mut draws = Draws(count as u64);
        let (mut touch, mut list, mut same) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..ROUNDS {
            let order: Vec<usize> = (0..TOUCHES).map(|_| address(draws.below(count as u64) as usize)).collect();
            touch.push(took(|| for &one in &order { drop(black_box(registry.notify(one))) }));
            registry.boundary(false);
            let mut names = Vec::new();
            list.push(took(|| { black_box(registry.take(|one| names.push(one))); }));
            let mut carried = 0;
            same.push(took(|| for (one, held) in held.iter_mut().enumerate() {
                let now = registry.observed_sequence(address(one)).unwrap();
                if now == *held { carried += 1 } else { *held = now }
            }));
            black_box((names, carried));
        }
        report.say(&format!("touch, {count} objects"), TOUCHES, touch);
        report.say(&format!("list after 10000 touches, {count} objects"), 1, list);
        report.say(&format!("is it the same, {count} objects"), count, same);
    }
    let set = DirtySet::new();
    set.offer(20_000);
    set.boundary(false);
    set.set_enabled(true);
    let mut draws = Draws(5);
    let few = (0..ROUNDS).map(|_| {
        for _ in 0..300 { drop(set.notify(draws.below(20_000) as usize)) }
        set.boundary(false);
        let mut names = Vec::new();
        let ns = took(|| { black_box(set.take(|one| names.push(one))); });
        black_box(names);
        ns
    }).collect();
    report.say("list after 300 touches, 20000 rows", 1, few);
    let (mut touch, mut list) = (Vec::new(), Vec::new());
    for _ in 0..ROUNDS {
        let order: Vec<usize> = (0..TOUCHES).map(|_| draws.below(20_000) as usize).collect();
        touch.push(took(|| for &one in &order { drop(black_box(set.notify(one))) }));
        set.boundary(false);
        let mut names = Vec::new();
        list.push(took(|| { black_box(set.take(|one| names.push(one))); }));
        black_box(names);
    }
    report.say("touch, 20000 rows", TOUCHES, touch);
    report.say("list after 10000 touches, 20000 rows", 1, list);

    let all: Vec<WatchRegistry> = (0..100).map(|_| {
        let registry = WatchRegistry::marking();
        registry.offer(1000);
        registry.boundary(false);
        registry.set_enabled(true);
        registry
    }).collect();
    let look = (0..ROUNDS).map(|_| took(|| for registry in &all { black_box(registry.boundary(false)); })).collect();
    report.say("a look at 100 watches", 1, look);
    drop(all);

    let registry = WatchRegistry::marking();
    registry.offer(20_000);
    registry.boundary(false);
    registry.set_enabled(true);
    for one in 0..20_000 { registry.sequence(0x1_4000_0000 + one * 0x90); }
    let crowded: Vec<u64> = (0..9).map(|_| {
        let all: Vec<u64> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8_u64).map(|thread| {
                let registry = &registry;
                scope.spawn(move || {
                    let mut draws = Draws(thread * 77 + 1);
                    let order: Vec<usize> = (0..100_000).map(|_| 0x1_4000_0000_usize + draws.below(20_000) as usize * 0x90).collect();
                    took(|| for &one in &order { drop(black_box(registry.notify(one))) })
                })
            }).collect();
            threads.into_iter().map(|thread| thread.join().unwrap()).collect()
        });
        all.iter().sum::<u64>() / 8
    }).collect();
    report.say("touch by eight threads at once", 100_000, crowded);

    let lane: SharedLane<u64> = SharedLane::new(4096, 64).unwrap();
    let (mut keep, mut free) = (Vec::new(), Vec::new());
    let bytes = [7_u8; 40];
    let mut entries = Vec::new();
    for _ in 0..ROUNDS {
        keep.push(took(|| for one in 0..1000_u64 {
            let mut kept = lane.reserve_bytes(bytes.len()).unwrap();
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), kept.bytes(), bytes.len()) };
            kept.publish(one);
        }));
        free.push(took(|| {
            lane.published_into(&mut entries, |&one| one).unwrap();
            for &(_, at) in &entries { black_box(lane.record(at).1.to_vec()); lane.release(at); }
            lane.advance(0);
        }));
    }
    report.say("keep 40 bytes", 1000, keep);
    report.say("read and let go of 40 bytes", 1000, free);
}

struct Told { encoder: FrameEncoder, scratch: ProjectionScratch, hour: i32, retention: BaselineRetention }
impl Told {
    fn new(retention: BaselineRetention) -> Self {
        let mut encoder = FrameEncoder::new();
        encoder.set_unencoded_filter(Some(|_| true));
        Self { encoder, scratch: ProjectionScratch::default(), hour: 100, retention }
    }
    fn hour(&mut self, table: TableId, tell: impl FnOnce(&mut Projection<'_>) -> TableInput) -> (u64, u64) {
        self.hour += 1;
        let mut input = None;
        let telling = {
            let mut projection = Projection::new(&self.encoder, 1, self.hour, false, &self.scratch);
            took(|| input = Some(tell(&mut projection)))
        };
        let mut frame = FrameInput { branch: 1, hour: self.hour, metrics: Metrics::default(), tables: std::array::from_fn(|_| unavailable("another table").into()) };
        frame.tables[table.index()] = input.unwrap();
        frame.metrics.table_ns[table.index()] = 1;
        let mut none = std::array::from_fn(|_| None);
        let (encoder, retention) = (&mut self.encoder, self.retention);
        let keeping = took(|| {
            let prepared = encoder.prepare_contained_keeping(frame, false, &mut none, |_| false, |_, error| Err(error)).unwrap();
            encoder.commit_retiring_mode(prepared, |id| if id == table { retention } else { BaselineRetention::Drop }).unwrap();
        });
        (telling, keeping)
    }
}

struct Division { row: DivisionRow, name: Vec<u8> }
#[derive(Clone, Copy, PartialEq)]
struct Note { owner: u32, logical: u32, expedition: u32, province: u32, template: u64, hit_points: i64, organisation: i64, group: u64 }

fn tables_told(report: &mut Report) {
    for (count, changes) in [(1_000_usize, 0_usize), (1_000, 10), (15_000, 0), (15_000, 150), (15_000, 15_000)] {
        let mut rows: Vec<ProvinceSupplyRow> = (0..count).map(|one| ProvinceSupplyRow { province: one as u32 * 3 + 1, controller_index: (one % 90) as u16, capital_country_index: (one % 90) as u16, supply_node_level: 0, naval_base_level: 0, flags: 1 }).collect();
        let mut told = Told::new(BaselineRetention::Full);
        let mut draws = Draws(count as u64 + changes as u64);
        let (mut telling, mut with_keeping) = (Vec::new(), Vec::new());
        for round in 0..ROUNDS + 1 {
            if round > 0 { for nth in 0..changes { let at = if changes == count { nth } else { draws.below(count as u64) as usize }; rows[at].supply_node_level = (round % 200) as u8 + 1; } }
            let (one, more) = told.hour(TableId::ProvinceSupply, |projection| scalar_table::<tables::ProvinceSupply, ProvinceSupplyRow>(Some(projection), Outcome::Rows { len: rows.len() }, &rows, |row| u128::from(row.province), Clone::clone));
            if round == 0 {
                report.say(&format!("whole table of {count} plain rows"), 1, vec![one]);
                report.say(&format!("with the encoder: whole table of {count} plain rows"), 1, vec![one + more]);
                continue;
            }
            telling.push(one);
            with_keeping.push(one + more);
        }
        report.say(&format!("{count} plain rows, {changes} changed"), 1, telling);
        report.say(&format!("with the encoder: {count} plain rows, {changes} changed"), 1, with_keeping);
    }
    for (count, changes) in [(1_000_usize, 0_usize), (10_000, 0), (10_000, 100), (10_000, 10_000)] {
        let mut rows: Vec<Division> = (0..count).map(|one| Division { row: DivisionRow { id: one as u64 * 5 + 1, roster_owner: 1, logical_owner: 1, expeditionary_owner: 0, province: one as u32, template: 7, hit_points: 2_000_000, organisation: 1_000_000, orders_group: 3, ..Default::default() }, name: format!("{one}. Infanterie-Division").into_bytes() }).collect();
        let mut told = Told::new(BaselineRetention::Meta);
        let mut draws = Draws(count as u64 + changes as u64);
        let mut telling = Vec::new();
        for round in 0..ROUNDS + 1 {
            if round > 0 { for nth in 0..changes { let at = if changes == count { nth } else { draws.below(count as u64) as usize }; rows[at].row.organisation = 1_000_000 - round as i64 * 10_000; } }
            let (one, _) = told.hour(TableId::Divisions, |projection| ledger_table::<tables::Divisions, Division, Note>(Some(projection), Outcome::Rows { len: rows.len() }, &rows, |one| u128::from(one.row.id), |_, one, record| {
                record.bytes(Some(&one.name));
                let row = &one.row;
                Some(Note { owner: row.roster_owner, logical: row.logical_owner, expedition: row.expeditionary_owner, province: row.province, template: row.template, hit_points: row.hit_points, organisation: row.organisation, group: row.orders_group })
            }, |one| one.row.clone()));
            if round > 0 { telling.push(one) }
        }
        report.say(&format!("{count} noted rows, {changes} changed"), 1, telling);
    }
    for (count, changes) in [(15_000_usize, 10_usize), (15_000, 1_000)] {
        let mut rows: Vec<ProvinceSupplyRow> = (0..count).map(|one| ProvinceSupplyRow { province: one as u32 * 3 + 1, controller_index: (one % 90) as u16, ..Default::default() }).collect();
        let mut told = Told::new(BaselineRetention::Full);
        let mut draws = Draws(9);
        let (mut telling, mut with_keeping) = (Vec::new(), Vec::new());
        for round in 0..ROUNDS + 1 {
            let mut touched: Vec<usize> = (0..changes).map(|_| draws.below(count as u64) as usize).collect();
            touched.sort_unstable();
            touched.dedup();
            if round == 0 { touched = (0..count).collect() } else { for &at in &touched { rows[at].supply_node_level = (round % 200) as u8 + 1; } }
            let some: Vec<ProvinceSupplyRow> = touched.iter().map(|&at| rows[at].clone()).collect();
            let named: Vec<u128> = some.iter().map(|row| u128::from(row.province)).collect();
            let (one, more) = told.hour(TableId::ProvinceSupply, |projection| projection.certified_keys(TableRows::from_rows::<tables::ProvinceSupply>(some), named, round == 0));
            if round > 0 {
                telling.push(one);
                with_keeping.push(one + more);
            }
        }
        report.say(&format!("{changes} keys of {count}"), 1, telling);
        report.say(&format!("with the encoder: {changes} keys of {count}"), 1, with_keeping);
    }
}

struct World { objects: Vec<[u64; 32]>, leaves: Vec<[u64; 8]>, list: Vec<u64> }
impl World {
    fn new(count: usize) -> Self {
        let place = |one: usize| one * 7919 % count;
        let leaves: Vec<[u64; 8]> = (0..count).map(|one| [one as u64; 8]).collect();
        let mut objects: Vec<[u64; 32]> = (0..count).map(|one| [one as u64 * 3; 32]).collect();
        for (one, object) in objects.iter_mut().enumerate() { object[0] = leaves[place(one)].as_ptr() as u64; }
        let list = (0..count).map(|one| objects[place(one)].as_ptr() as u64).collect();
        Self { objects, leaves, list }
    }
}

fn walk(log: &mut RawLog<2>, memory: &impl Memory, world: &World) {
    let Some(list) = log.take(memory, world.list.as_ptr() as usize, world.list.len() * 8, 1) else { return };
    let word = |log: &RawLog<2>, at: usize| u64::from_le_bytes(log.bytes.get(at..at + 8).unwrap().try_into().unwrap()) as usize;
    for one in 0..world.list.len() {
        let object = word(log, list + one * 8);
        let Some(first) = log.take(memory, object, 8, 1) else { return };
        let leaf = word(log, first);
        let _ = log.take(memory, object + 0x40, 16, 1);
        let _ = log.take(memory, leaf, 24, 1);
    }
}

fn logs(report: &mut Report) {
    let live = unsafe { LiveMemory::new() };
    for count in [500_usize, 5_000, 50_000] {
        let mut world = World::new(count);
        for (is_planned, what) in [(false, "without a plan"), (true, "")] {
            let mut log = RawLog::<2>::new(count * 3 + 1, count * 56);
            if is_planned { log.initialize_read_plan(count * 3 + 1, count * 2 + 1, count * 16) }
            let (mut gate, mut ready, mut again) = (Vec::new(), Vec::new(), Vec::new());
            for round in 0..ROUNDS {
                world.objects[round % count][9] += 1;
                world.leaves[round % count][1] += 1;
                gate.push(took(|| {
                    log.clear();
                    if !is_planned { walk(&mut log, &live, &world) } else {
                        if !log.begin_planned_capture(&live, [1, 2, 3, 4]) { walk(&mut log, &live, &world) }
                        log.finish_planned_capture();
                    }
                }));
                if round == 2 && is_planned { assert!(log.planned_capture_succeeded()) }
                let mut kept = None;
                ready.push(took(|| {
                    kept = Some(Recorded::build(&log).unwrap());
                }));
                let kept = kept.unwrap();
                let mut sum = 0;
                again.push(took(|| for &object in &world.list {
                    let (mut word, mut two, mut three) = ([0; 8], [0; 16], [0; 24]);
                    assert!(kept.copy(object as usize, &mut word));
                    let leaf = u64::from_le_bytes(word) as usize;
                    assert!(kept.copy(object as usize + 0x40, &mut two));
                    assert!(kept.copy(leaf, &mut three));
                    sum += u64::from(two[0]) + u64::from(three[0]);
                }));
                black_box(sum);
                drop(kept);
                let planning = took(|| if is_planned { log.prepare_read_plan() });
                *ready.last_mut().unwrap() += planning;
            }
            let what = if what.is_empty() { String::new() } else { format!("{what}: ") };
            report.say(&format!("{what}copy {count} objects"), 1, gate);
            report.say(&format!("{what}get ready to read {count} objects"), 1, ready);
            report.say(&format!("{what}read {count} objects from the copy"), 1, again);
        }
    }
}

pub fn run(out: &str) -> Result<(), Box<dyn Error>> {
    let mut report = Report { text: String::new() };
    hooks(&mut report);
    tables_told(&mut report);
    logs(&mut report);
    std::fs::write(out, report.text)?;
    Ok(())
}
