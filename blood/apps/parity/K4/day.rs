//! The recorded day: every call of a function that this unit's hooks stand at, with today's callbacks, and the memory as the trace has it at the place where they looked at it that day.
//!
//! Each thread of the game is played by a thread of ours, so that what a callback keeps for its thread stays with it; only one of them runs at a time.
use crate::{Answers, Hook, Playing, pages::Pages, playing, trace::{MORE, LATE, LOOSE, Reader, Replayed}};
use engine_native_memory::Memory;
use engine_trace::format::Kind;
use std::{cell::RefCell, collections::HashMap, error::Error, io::Write as _, sync::{Mutex, mpsc}};

#[derive(Clone)]
struct Called { which: usize, args: [u64; 8], caller: u64, tags: [u64; 2], thread: u32, frame: u64, result: u64, returns: bool }
struct Moment { call: usize, is_after: bool }

/// Where in the trace each call is looked at: behind the mark that its family has gone in, or, without one, at the hook; and behind the mark that the game's function is back.
fn plan(file: &[u8], hooks: &[Hook], base: usize) -> Result<(Vec<Called>, HashMap<u64, Vec<Moment>>), Box<dyn Error>> {
    let mut reader = Reader::new(file)?;
    let places: HashMap<u64, usize> = hooks.iter().enumerate().filter(|(_, hook)| hook.module != "others").filter_map(|(i, hook)| Some((engine_sites::at(base, engine_sites::Rva(hook.site))? as u64, i))).collect();
    let (mut calls, mut moments): (Vec<Called>, HashMap<u64, Vec<Moment>>) = Default::default();
    let mut known: HashMap<u32, usize> = HashMap::new();
    let mut newest: HashMap<u32, Option<usize>> = HashMap::new();
    let mut inside: HashMap<u32, Vec<Option<usize>>> = HashMap::new();
    let mut waiting: HashMap<u32, usize> = HashMap::new();
    while let Some(step) = reader.next()? {
        if [MORE, LATE, LOOSE].contains(&step.kind) { continue }
        let Some(kind) = Kind::from_word(step.kind) else { continue };
        if matches!(kind, Kind::Hook | Kind::FamilyIn | Kind::FamilyOut | Kind::OriginalCalled | Kind::OriginalReturned) {
            if let Some(call) = waiting.remove(&step.thread) {
                let place = if kind == Kind::FamilyIn { step.number } else { calls[call].frame };
                moments.entry(place).or_default().push(Moment { call, is_after: false });
            }
        }
        match kind {
            Kind::Site => { if let Some(&which) = places.get(&step.long(0)) { known.insert(step.what, which); } }
            Kind::Hook => {
                // Until the game's function is called, the newest hook of the thread is the one that will call it.
                let own = known.get(&step.what).copied();
                newest.insert(step.thread, own.map(|which| {
                    let stack = |i: usize| step.long(17 + i);
                    let args = if hooks[which].module == "gains" { [step.long(12), 0, 0, 0, 0, 0, 0, 0] } else { [step.long(0), step.long(1), step.long(6), step.long(7), stack(5), stack(6), stack(7), stack(8)] };
                    calls.push(Called { which, args, caller: stack(0), tags: [step.long(4), step.long(5)], thread: step.thread, frame: step.number, result: 0, returns: false });
                    waiting.insert(step.thread, calls.len() - 1);
                    calls.len() - 1
                }));
            }
            Kind::OriginalCalled => inside.entry(step.thread).or_default().push(newest.remove(&step.thread).flatten()),
            Kind::OriginalReturned => if let Some(Some(call)) = inside.entry(step.thread).or_default().pop() {
                calls[call].result = if step.body.len() >= 8 { step.long(0) } else { 0 };
                calls[call].returns = true;
                moments.entry(step.number).or_default().push(Moment { call, is_after: true });
            },
            _ => {}
        }
    }
    Ok((calls, moments))
}

enum Happened { Read(u64, Vec<u8>), Refused(u64, usize), Call(String), End(u64) }
type Told = (Vec<Happened>, Vec<(usize, u64)>, Vec<String>);
enum Order { Call(usize), Return(u64), Tell(mpsc::Sender<Told>), Stop }
static MEMORY: Mutex<Option<Replayed>> = Mutex::new(None);
thread_local! {
    static HAPPENED: RefCell<Vec<Happened>> = const { RefCell::new(Vec::new()) };
    static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static WORK: RefCell<Option<(mpsc::Receiver<Order>, mpsc::Sender<bool>, &'static [Called])>> = const { RefCell::new(None) };
}

pub fn read(address: usize, to: &mut [u8]) -> bool {
    let is_read = MEMORY.lock().unwrap().as_ref().unwrap().copy(address, to);
    let what = if is_read { Happened::Read(address as u64, to.to_vec()) } else { Happened::Refused(address as u64, to.len()) };
    if !to.is_empty() { HAPPENED.with_borrow_mut(|happened| happened.push(what)) }
    is_read
}
/// In the middle of a callback: the game's function runs, and others that are hooked, until the trace says that it is back.
pub fn original() -> usize {
    flush();
    WORK.with_borrow(|work| work.as_ref().unwrap().1.send(false).unwrap());
    serve() as usize
}
/// What was read so far belongs before the call.
fn flush() {
    let line = LINES.with_borrow_mut(|lines| std::mem::take(lines.last_mut().unwrap()));
    if !line.is_empty() { HAPPENED.with_borrow_mut(|happened| happened.push(Happened::Call(line))) }
}
/// Does what the trace orders until the function that is under way comes back.
fn serve() -> u64 {
    loop {
        let (order, calls) = WORK.with_borrow(|work| { let work = work.as_ref().unwrap(); (work.0.recv().unwrap(), work.2) });
        match order {
            Order::Return(result) => return result,
            Order::Stop => return 0,
            Order::Tell(to) => to.send((HAPPENED.take(), collector_hooks::journal::take(), collector_observers::event_feed_observer::parity::take())).unwrap(),
            Order::Call(call) => {
                let call = &calls[call];
                let hook = &playing().hooks[call.which];
                LINES.with_borrow_mut(|lines| lines.push(format!("C {:x} {:x} {:x} {:x} {}", hook.site, call.caller, call.tags[0], call.tags[1], call.args.map(|arg| format!("{arg:x}")).join(" "))));
                playing().run(call.which, call.args, call.caller, call.tags);
                flush();
                LINES.with_borrow_mut(|lines| lines.pop());
                HAPPENED.with_borrow_mut(|happened| happened.push(Happened::End(if call.returns { call.result } else { 0 })));
                WORK.with_borrow(|work| work.as_ref().unwrap().1.send(true).unwrap());
            }
        }
    }
}

/// The script for our side: what the callbacks have read, before each call.
struct Script { known: Pages, text: String, steps: u64 }
impl Script {
    fn add(&mut self, happened: Vec<Happened>) {
        self.text += &format!("S {}\n", self.steps);
        self.steps += 1;
        for one in happened {
            match one {
                Happened::Read(address, bytes) => {
                    let mut old = vec![0; bytes.len()];
                    if self.known.get(address, &mut old) && old == bytes { continue }
                    self.known.put(address, &bytes, |_| ());
                    self.text += &format!("W {address:x} {}\n", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
                }
                Happened::Refused(address, len) => {
                    if address == 0 || !self.known.get(address, &mut vec![0; len]) { continue }
                    self.known.forget(address, len);
                    self.text += &format!("F {address:x} {len:x}\n");
                }
                Happened::Call(line) => { self.text += &line; self.text.push('\n') }
                Happened::End(result) => self.text += &format!("E {result:x}\n"),
            }
        }
    }
}

struct Worker { orders: mpsc::Sender<Order>, answers: mpsc::Receiver<bool>, open: Vec<usize>, _thread: std::thread::JoinHandle<()> }

pub fn run(trace: &str, input: &str, out: &str, marks: &str, walks: &str, mut answers: Answers) -> Result<(), Box<dyn Error>> {
    let file = std::fs::read(trace)?;
    let mut reader = Reader::new(&file)?;
    let base = playing().base;
    if reader.base as usize != base { return Err("the trace has another base".into()) }
    let (calls, moments) = plan(&file, &playing().hooks, base)?;
    let calls: &'static [Called] = Box::leak(calls.into_boxed_slice());
    let (mut input, mut out) = (std::io::BufWriter::new(std::fs::File::create(input)?), std::io::BufWriter::new(std::fs::File::create(out)?));
    input.write_all(&(base as u64).to_le_bytes())?;
    crate::start_all(base);
    answers.go_on(1);
    answers.counts = crate::counts();
    *MEMORY.lock().unwrap() = Some(Replayed::default());
    let answers: &'static Mutex<Answers> = Box::leak(Box::new(Mutex::new(answers)));
    static SCRIPT: Mutex<Script> = Mutex::new(Script { known: Pages(std::collections::BTreeMap::new()), text: String::new(), steps: 0 });
    static TOLD: Mutex<String> = Mutex::new(String::new());
    let (mut marks, mut walks) = (std::io::BufWriter::new(std::fs::File::create(marks)?), std::io::BufWriter::new(std::fs::File::create(walks)?));
    let mut walk = Walk::new()?;
    let mut workers: HashMap<u32, Worker> = HashMap::new();
    let mut counts = vec![[0_u64; 2]; playing().hooks.len()];
    let mut hour = 0;
    let begin = |hour: i32| { SCRIPT.lock().unwrap().known = Pages::default(); *TOLD.lock().unwrap() = format!("game {hour}\n") };
    begin(0);
    let mut next = reader.next()?;
    loop {
        let step = next.take();
        let is_new_hour = step.as_ref().is_none_or(|step| step.kind == Kind::GateClosed as u32 && step.what == 1);
        if is_new_hour {
            let text = std::mem::take(&mut SCRIPT.lock().unwrap().text);
            out.write_all(TOLD.lock().unwrap().as_bytes())?;
            crate::put_game(&mut input, &Pages::default(), &format!("game {hour}\n{text}"))?;
            hour += 1;
            begin(hour);
        }
        let Some(step) = step else { break };
        MEMORY.lock().unwrap().as_mut().unwrap().apply(&step);
        next = reader.next()?;
        while let Some(more) = next.take_if(|step| step.kind == MORE || step.kind == LATE) { MEMORY.lock().unwrap().as_mut().unwrap().apply(&more); next = reader.next()?; }
        if step.kind == Kind::GateClosed as u32 && step.what == 1 {
            let touched = std::mem::take(&mut answers.lock().unwrap().hour);
            writeln!(marks, "hour {hour}")?;
            for (name, keys) in &touched { writeln!(marks, "{name} {}", keys.as_ref().map_or("every".into(), |keys| keys.iter().map(u64::to_string).collect::<Vec<_>>().join(" ")))?; }
            let memory = MEMORY.lock().unwrap();
            walks.write_all(walk.hour(memory.as_ref().unwrap(), base, step.long(0) as usize, hour, touched).as_bytes())?;
        }
        // What another thread has read late comes in a step of its own that has the number of the one before it.
        if step.kind == LOOSE { continue }
        for moment in moments.get(&step.number).into_iter().flatten() {
            let call = &calls[moment.call];
            let worker = workers.entry(call.thread).or_insert_with(|| {
                let (orders, to_do) = mpsc::channel();
                let (done, results) = mpsc::channel();
                let thread = std::thread::Builder::new().stack_size(4 << 20).spawn(move || {
                    collector_hooks::journal::start();
                    collector_observers::event_feed_observer::parity::open_door(playing().base);
                    WORK.set(Some((to_do, done, calls)));
                    serve();
                }).unwrap();
                Worker { orders, answers: results, open: vec![], _thread: thread }
            });
            if !moment.is_after {
                counts[call.which][usize::from(!call.returns)] += 1;
                worker.orders.send(Order::Call(moment.call))?;
                if !worker.answers.recv()? {
                    worker.open.push(moment.call);
                    if !call.returns { worker.orders.send(Order::Return(0))?; worker.answers.recv()?; worker.open.pop(); }
                }
            } else {
                let last = worker.open.pop();
                if last != Some(moment.call) {
                    let name = |call: usize| format!("{} {} at {}", playing().hooks[calls[call].which].module, playing().hooks[calls[call].which].index, calls[call].frame);
                    return Err(format!("{} comes back at {}, but {} is under way", name(moment.call), step.number, last.map_or("nothing".into(), name)).into())
                }
                worker.orders.send(Order::Return(call.result))?;
                worker.answers.recv()?;
            }
            if worker.open.is_empty() {
                // The tree is complete. What it has done lies with its thread, which is asked for it.
                let (tell, told) = mpsc::channel();
                worker.orders.send(Order::Tell(tell))?;
                let (happened, notes, facts) = told.recv()?;
                let mut script = SCRIPT.lock().unwrap();
                let number = script.steps;
                script.add(happened);
                drop(script);
                let mut told = TOLD.lock().unwrap();
                *told += &format!("step {number} {} {}\ncalls {:x}\n", playing().hooks[call.which].module, playing().hooks[call.which].index, playing().hooks[call.which].site);
                answers.lock().unwrap().step_of(&mut told, &crate::places(), number as i32 + 2, notes, facts);
            }
        }
    }
    for (hook, counts) in playing().hooks.iter().zip(counts) { if counts != [0, 0] { eprintln!("{} {} {:x}: {} calls, {} without a way back", hook.module, hook.index, hook.site, counts[0] + counts[1], counts[1]) } }
    let memory = MEMORY.lock().unwrap();
    let told = memory.as_ref().unwrap().told.borrow();
    eprintln!("reads {}, at their place {}, older {}, refused {}, holes {}", told.reads, told.exact, told.carried, told.refused + told.refused_earlier, told.holes.len());
    eprintln!("unknown registries {:?}", answers.lock().unwrap().unknown);
    for worker in workers.values() { worker.orders.send(Order::Stop)? }
    Ok(())
}

/// The walk over the provinces at each capture, with the marks of the hour before it.
struct Walk { capture: engine_native::cprovince::Capture, marks: [Vec<usize>; 4], lost: [u64; 4], last: Vec<String> }
impl collector_observers::territory_changes::Changes for Walk {
    fn take_states(&self, _: &mut dyn FnMut(usize)) -> Option<u64> { None }
    fn take_provinces(&self, provinces: &mut dyn FnMut(usize), states: &mut dyn FnMut(usize)) -> Option<[u64; 2]> {
        self.marks[0].iter().for_each(|&id| provinces(id));
        self.marks[1].iter().for_each(|&id| states(id));
        Some([self.lost[0], self.lost[1]])
    }
    fn take_building_provinces(&self, visit: &mut dyn FnMut(usize)) -> Option<u64> { self.marks[2].iter().for_each(|&id| visit(id)); Some(self.lost[2]) }
    fn take_modifier_states(&self, visit: &mut dyn FnMut(usize)) -> Option<u64> { self.marks[3].iter().for_each(|&id| visit(id)); Some(self.lost[3]) }
}
impl Walk {
    fn new() -> Result<Self, Box<dyn Error>> {
        use engine_native::cprovince::{Capture, carry::RowStore, controller_areas::Store};
        let mut capture = Capture::try_with_capacity(0, 0, 0)?;
        capture.province_store = Some(Box::new(RowStore::new()));
        capture.area_store = Some(Box::new(Store::new()));
        Ok(Self { capture, marks: Default::default(), lost: [1; 4], last: vec![] })
    }
    fn hour(&mut self, memory: &Replayed, base: usize, state: usize, hour: i32, touched: std::collections::BTreeMap<String, Option<std::collections::BTreeSet<u64>>>) -> String {
        use engine_native_memory::walk::Outcome;
        for (i, name) in ["Provinces", "ProvinceStates", "BuildingProvinces", "ModifierStates"].into_iter().enumerate() {
            self.marks[i] = match touched.get(name) { None => vec![], Some(Some(keys)) => keys.iter().map(|&key| key as usize).collect(), Some(None) => { self.lost[i] += 1; vec![] } };
        }
        let mut capture = std::mem::replace(&mut self.capture, engine_native::cprovince::Capture::try_with_capacity(0, 0, 0).unwrap());
        let take = collector_observers::province_changes::take(self, &mut capture);
        let outcome = capture.walk_carrying(memory, base, state, take);
        let outcome = collector_observers::area_changes::capture(&mut capture, outcome, memory, base, take);
        let mut text = String::new();
        let or_not = |value: Option<u32>| value.map_or("-".into(), |value| value.to_string());
        if let Outcome::Rows { len } = outcome {
            text += &format!("hour {hour} read {len}\n");
            let c = capture.province_store.as_ref().unwrap().counts();
            text += &format!("counts {} {} {} {} {}\n", c.carried, c.read, c.refreshed, c.quiet, c.full);
            self.last.resize(self.last.len().max(len), String::new());
            for (i, r) in capture.rows[..len].iter().enumerate() {
                let line = format!("{} {} {} {} {} {} {} {} {} {} {} {}\n", r.id, r.state, r.owner, r.controller, r.victory_points, r.fort_positive, r.move_gate, r.port_sea, r.fort_bunker.map_or("-".into(), |value| value.to_string()), or_not(r.controller_area), or_not(r.owner_area), or_not(r.area_node));
                if self.last[i] != line { text += &line; self.last[i] = line }
            }
            for node in &capture.area_nodes.nodes {
                text += &format!("area {} {}", node.label, or_not(node.first_land));
                match capture.area_nodes.neighbours(node) { Some(near) => near.iter().for_each(|id| text += &format!(" {id}")), None => text += " -" }
                text.push('\n');
            }
        } else { text += &format!("hour {hour} {outcome:?} 0\n") }
        self.capture = capture;
        text
    }
}
