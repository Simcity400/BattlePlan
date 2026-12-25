use collector_ledger_tables::event_feed::Captured;
use collector_observers::{
    event_feed_observer::{self as feed, played as ties},
    script_event_observer::{self as scripts, played},
    war_provenance::{self, PoliticsScope},
};
use engine_native::{ccountry, cgame_state};
use engine_native_memory::{memory::LiveMemory, read};
use replay_data::event_feed_rows::{EventFeedCountry, EventFeedHistoryRow, EventFeedScript, EventFeedScriptChange, EventFeedSource};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    error::Error,
    fmt::Write,
    time::Instant,
};

struct Counted;
static mut ALLOCATIONS: u64 = 0;
static mut BYTES: u64 = 0;
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe {
            ALLOCATIONS += 1;
            BYTES += layout.size() as u64;
            System.alloc(layout)
        }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe { System.dealloc(at, layout) }
    }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        unsafe {
            ALLOCATIONS += 1;
            BYTES += size as u64;
            System.realloc(at, layout, size)
        }
    }
}
#[global_allocator]
static HEAP: Counted = Counted;

const BASE: usize = 0x10_0000_0000;
const WAR: usize = 0xd8b6b8;
const ANNEX: usize = 0x71d4c8;
const DELAYED_PASS: usize = 0x744760;
const TARGETED_SELECTION: usize = 0x77dab0;
const EXTEND_MISSION: usize = 0x3623e1;
const EXTEND_REMOVAL: usize = 0x36245c;

unsafe extern "system" {
    fn VirtualAlloc(at: usize, bytes: usize, how: u32, access: u32) -> usize;
}

enum Line {
    Game(u64, bool),
    Pages(usize, usize),
    Write(usize, Vec<u8>),
    Hook(usize, [usize; 11]),
    Tap(usize, [usize; 17]),
    End(usize),
    Runs(String, usize, usize, usize),
    Power(usize, u32, i64, i64),
    Anew(usize),
    Loaded,
    Look { hour: i32, forced: bool, lost: bool },
}

fn parse(text: &str) -> Result<Vec<Line>, Box<dyn Error>> {
    let hex = |word: &str| usize::from_str_radix(word, 16);
    let mut lines = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split(' ').collect();
        lines.push(match words[0] {
            "G" => Line::Game(words[1].parse()?, words[2] == "1"),
            "P" => Line::Pages(hex(words[1])?, hex(words[2])?),
            "W" => Line::Write(hex(words[1])?, (0..words[2].len() / 2).map(|i| u8::from_str_radix(&words[2][i * 2..i * 2 + 2], 16)).collect::<Result<_, _>>()?),
            "H" => {
                let mut all = [0; 11];
                for (to, word) in all.iter_mut().zip(&words[2..]) {
                    *to = hex(word)?;
                }
                Line::Hook(hex(words[1])?, all)
            }
            "T" => {
                let mut all = [0; 17];
                for (to, word) in all.iter_mut().zip(&words[2..]) {
                    *to = hex(word)?;
                }
                Line::Tap(hex(words[1])?, all)
            }
            "E" => Line::End(hex(words[1])?),
            "D" => Line::Runs(words[1].into(), hex(words[2])?, hex(words[3])?, hex(words[4])?),
            "Q" => Line::Power(hex(words[1])?, words[2].parse()?, words[3].parse()?, words[4].parse()?),
            "Y" => Line::Anew(hex(words[1])?),
            "N" => Line::Loaded,
            "B" => Line::Look { hour: words[1].parse()?, forced: words[2] == "1", lost: words[3] == "1" },
            other => return Err(format!("a line that begins with {other}").into()),
        });
    }
    Ok(lines)
}

#[derive(Clone, Copy, Default)]
struct Spent {
    times: u64,
    ns: u64,
    allocations: u64,
    bytes: u64,
}
const HOOKS: usize = 0;
const FIRST: usize = 1;
const QUIET: usize = 2;
const BUSY: usize = 3;
fn heap() -> (u64, u64) {
    unsafe { (ALLOCATIONS, BYTES) }
}

struct Player {
    nested: Vec<u64>,
    spent: [Spent; 4],
    is_busy: bool,
    lines: &'static [Line],
    at: usize,
    text: String,
    last: Option<i32>,
    was_loaded: bool,
    hooks: HashMap<usize, usize>,
    moved: bool,
    blocks: BTreeSet<usize>,
}
thread_local! { static PLAYER: RefCell<Option<Player>> = const { RefCell::new(None) }; }
fn with<T>(run: impl FnOnce(&mut Player) -> T) -> T {
    PLAYER.with_borrow_mut(|player| run(player.as_mut().expect("a script")))
}

fn hooked(run: impl FnOnce()) {
    with(|player| {
        player.nested.push(0);
        player.is_busy = true;
    });
    let (began, before) = (Instant::now(), heap());
    run();
    let (spent, after) = (began.elapsed().as_nanos() as u64, heap());
    with(|player| {
        let inside = player.nested.pop().unwrap();
        let sum = &mut player.spent[HOOKS];
        sum.times += 1;
        sum.ns += spent.saturating_sub(inside);
        sum.allocations += u64::from(inside == 0) * (after.0 - before.0);
    });
}
/// What the clock itself adds to each hook: the same four readings around nothing.
fn clock_alone() -> u64 {
    let mut sum = 0;
    for _ in 0..CLOCKED {
        let began = Instant::now();
        let inner = Instant::now();
        let inside = inner.elapsed().as_nanos() as u64;
        sum += (began.elapsed().as_nanos() as u64).saturating_sub(inside);
    }
    sum
}
const CLOCKED: u64 = 100_000;
fn game_goes_on() -> usize {
    let began = Instant::now();
    let result = go();
    let spent = began.elapsed().as_nanos() as u64;
    with(|player| *player.nested.last_mut().unwrap() += spent);
    result
}

unsafe extern "system-unwind" fn original(_: usize, _: usize, _: usize, _: usize, _: usize, _: usize) -> usize {
    game_goes_on()
}

fn go() -> usize {
    loop {
        let (lines, at) = with(|player| {
            player.at += 1;
            (player.lines, player.at - 1)
        });
        let Some(line) = lines.get(at) else { return 0 };
        match line {
            Line::Game(..) => {
                with(|player| player.at = at);
                return 0;
            }
            Line::Pages(address, bytes) => with(|player| {
                for page in (*address..*address + *bytes).step_by(0x10000) {
                    if player.blocks.insert(page) {
                        assert_eq!(unsafe { VirtualAlloc(page, 0x10000, 0x3000, 4) }, page, "the place {page:x} is taken");
                    }
                    unsafe { std::ptr::write_bytes(page as *mut u8, 0, 0x10000) };
                }
            }),
            Line::Write(address, bytes) => unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), *address as *mut u8, bytes.len()) },
            Line::Hook(place, words) => hooked(|| hook(*place, *words)),
            Line::Tap(place, words) => {
                let registers: collector_hooks::hook::Registers = unsafe { std::mem::transmute::<[usize; 16], _>(words[..16].try_into().unwrap()) };
                let moved = with(|player| player.moved);
                hooked(|| assert!(unsafe { played::tap(*place, &registers, moved) }, "no tap at {place:x}"));
            }
            Line::End(result) => return *result,
            Line::Runs(kind, definition, country, selector) => {
                let _scope = war_provenance::politics(if kind == "timeout" { PoliticsScope::DecisionTimeout } else { PoliticsScope::Decision }, 0);
                match kind.as_str() {
                    "timeout" => scripts::decision(EventFeedSource::DecisionTimeoutEffect, *definition, *country, Some(*selector)),
                    "decision" => scripts::decision(EventFeedSource::DecisionSelected, *definition, *country, None),
                    _ => {}
                }
                go();
            }
            Line::Power(country, number, before, after) => feed::decisions::political_balance(*country, *number, 0, *before, *after),
            Line::Anew(country) => feed::reset_delayed_country(*country),
            Line::Loaded => {
                collector_primitives::world_lifetime::invalidate();
                with(|player| player.was_loaded = true);
            }
            Line::Look { hour, forced, lost } => look(*hour, *forced, *lost),
        }
    }
}

fn hook(place: usize, words: [usize; 11]) {
    let [a, b, c, d, e, f, r15, rsi, rdi, rbp, rsp] = words;
    match place {
        WAR | ANNEX => unsafe {
            ties::tie(u32::from(place == ANNEX), [a, b, c, d, rdi, rbp, rsp], || {
                game_goes_on();
            })
        },
        DELAYED_PASS => {
            scripts::delayed_pass(a, game_goes_on);
        }
        TARGETED_SELECTION => {
            let _scope = war_provenance::politics(PoliticsScope::TargetedDecision, 0);
            scripts::targeted_selection(game_goes_on);
        }
        _ => {
            let callback = with(|player| *player.hooks.get(&place).unwrap_or_else(|| panic!("no hook at {place:x}")));
            let run: unsafe extern "system-unwind" fn(usize, usize, usize, usize, usize, usize) -> usize = unsafe { std::mem::transmute(callback) };
            let third = match place {
                EXTEND_MISSION => r15,
                EXTEND_REMOVAL => rsi,
                _ => c,
            };
            unsafe { run(a, b, third, d, e, f) };
        }
    }
}

fn look(hour: i32, forced: bool, lost: bool) {
    use collector_primitives::world_lifetime;
    let memory = unsafe { LiveMemory::new() };
    let state = read::<u64>(&memory, engine_sites::at(BASE, cgame_state::SINGLETON_RVA).unwrap()).unwrap() as usize;
    let continuous = with(|player| !std::mem::take(&mut player.was_loaded) & (player.last.replace(hour) == Some(hour - 1)));
    world_lifetime::boundary(world_lifetime::generation(), true);
    let (began, before) = (Instant::now(), heap());
    let mut pack = Captured::vacant();
    unsafe { pack.drain(hour, !continuous) };
    if forced || !continuous || feed::recovery_pending() {
        if let Some(context) = feed::begin_delayed_census(BASE, state, hour, forced || !continuous) {
            let mut complete = false;
            if let Ok(countries) = ccountry::Reader::new(&memory, BASE, state) {
                complete = true;
                for slot in 1..countries.count() {
                    match countries.at(slot) {
                        Ok(Some(country)) => feed::baseline_delayed_country(&memory, context, country),
                        Ok(None) => {}
                        Err(_) => complete = false,
                    }
                }
            }
            feed::finish_delayed_census(context, complete);
        }
    }
    unsafe { pack.seal() };
    if lost {
        unsafe { pack.discard() };
        return;
    }
    let prepared = pack.prepare_pack().unwrap().expect("a row");
    let (spent, after) = (began.elapsed().as_nanos() as u64, heap());
    with(|player| {
        let kind = if !continuous { FIRST } else if std::mem::take(&mut player.is_busy) { BUSY } else { QUIET };
        let sum = &mut player.spent[kind];
        (sum.times, sum.ns) = (sum.times + 1, sum.ns + spent);
        (sum.allocations, sum.bytes) = (sum.allocations + after.0 - before.0, sum.bytes + after.1 - before.1);
    });
    with(|player| push_row(&mut player.text, hour, prepared.row()));
    unsafe { feed::accepted(&prepared) }.unwrap();
}

fn country(of: EventFeedCountry) -> String {
    format!("{}/{}/{}", of.reference, of.id, of.instance)
}
fn maybe<T: ToString>(value: Option<T>) -> String {
    value.map_or("-".into(), |known| known.to_string())
}
fn plain(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| if (0x21..0x7f).contains(&byte) && byte != 0x25 { char::from(byte).to_string() } else { format!("%{byte:02x}") }).collect()
}
fn push_row(text: &mut String, hour: i32, row: &EventFeedHistoryRow) {
    write!(text, "hour {hour} read {} coverage {} outstanding {} refusals {}", row.read_hour, row.coverage as u8, row.outstanding, row.script_refusals).unwrap();
    if let Some(why) = &row.failure {
        write!(text, " failure {}", String::from_utf8_lossy(why)).unwrap();
    }
    text.push('\n');
    if let Some(counts) = row.counts {
        writeln!(text, "counts {} {} {} {}", counts.acquired, counts.settled, counts.failed, counts.rejected).unwrap();
    }
    for event in &row.events {
        write!(text, "event {} age {} source {} actor {} target {}", event.sequence, i64::from(row.read_hour) - i64::from(event.hour), event.source as u8, country(event.actor), country(event.target)).unwrap();
        if let replay_data::rows::Recorded::Value(cause) = &event.cause {
            write!(text, " cause {} {} {} {} {} {}", cause.route as u8, cause.within as u8, maybe(cause.conference), maybe(cause.state), maybe(cause.reason), cause.flags).unwrap();
            if let Some(ally) = cause.ally {
                write!(text, " ally {}", country(ally)).unwrap();
            }
        }
        if let Some(script) = event.script {
            push_script(text, row, script);
        }
        text.push('\n');
    }
}
fn push_script(text: &mut String, row: &EventFeedHistoryRow, script: EventFeedScript) {
    let token = &row.script_tokens[script.token_start as usize..(script.token_start + script.token_len) as usize];
    write!(text, " token {}", if script.token_unrecorded { "?".into() } else { plain(token) }).unwrap();
    if let Some(event) = script.native_event {
        write!(text, " event {}/{}", event.kind, event.id).unwrap();
    }
    write!(text, " instance {} option {} for {} {} state {} days {}", maybe(script.instance), maybe(script.option), maybe(script.country_target), maybe(script.numeric_target), maybe(script.lifecycle), maybe(script.days)).unwrap();
    if let Some(change) = script.change {
        push_change(text, change);
    }
    if script.scope_unrecorded {
        text.push_str(" scopes ?");
    }
    for scope in &row.script_scopes[script.scope_start as usize..(script.scope_start + script.scope_len) as usize] {
        write!(text, " [{} {},{} {},{},{} {}", scope.country, scope.random[0], scope.random[1], scope.bindings[0], scope.bindings[1], scope.bindings[2], scope.state).unwrap();
        for reference in scope.references {
            write!(text, " {reference:x}").unwrap();
        }
        write!(
            text,
            " {} {} {} {} {} {}",
            maybe(scope.strategic_region),
            scope.combat_context_unrecorded,
            scope.target_storage_unrecorded,
            scope.tooltip_storage_unrecorded,
            scope.country_attempted,
            maybe(scope.country_id)
        )
        .unwrap();
        if let Some(names) = &scope.country_names {
            for name in names {
                write!(text, " {}", plain(name.as_bytes())).unwrap();
            }
        }
        text.push(']');
    }
}
fn push_change(text: &mut String, change: EventFeedScriptChange) {
    use EventFeedScriptChange as Change;
    match change {
        Change::Decision(of) => {
            write!(text, " decision {} list {} flags {} ordinal {}", of.operation as u8, of.container, of.flags, of.ordinal).unwrap();
            if let Some(power) = of.political_power {
                write!(text, " power {power}").unwrap();
            }
        }
        Change::PendingBaseline => text.push_str(" pending-baseline"),
        Change::PendingStored { due_hour } => write!(text, " pending-stored {due_hour}").unwrap(),
        Change::PendingReady => text.push_str(" pending-ready"),
        Change::PendingRemoved => text.push_str(" pending-removed"),
        Change::FiredBaseline => text.push_str(" fired-baseline"),
        Change::FiredMember => text.push_str(" fired-member"),
        Change::FiredRemoved => text.push_str(" fired-removed"),
        Change::FiredReady => text.push_str(" fired-ready"),
        Change::DelayedBaseline => text.push_str(" delayed-baseline"),
        Change::DelayedStored { remaining } => write!(text, " delayed-stored {remaining}").unwrap(),
        Change::DelayedReady => text.push_str(" delayed-ready"),
        Change::DelayedEmpty => text.push_str(" delayed-empty"),
        Change::DelayedAdvance { count, finished } => write!(text, " delayed-advance {count} {finished}").unwrap(),
        Change::DelayedRemoved { iteration, visited } => write!(text, " delayed-removed {iteration} {visited}").unwrap(),
        Change::DelayedRefused => text.push_str(" delayed-refused"),
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [script, out] = args.as_slice() else { return Err("plots SCRIPT OUT".into()) };
    let lines: &'static [Line] = parse(&std::fs::read_to_string(script)?)?.leak();
    collector_primitives::world_lifetime::set_enabled(true);
    war_provenance::base_for_test(BASE);
    PLAYER.set(Some(Player {
        lines,
        at: 0,
        text: String::new(),
        last: None,
        was_loaded: false,
        hooks: played::callbacks(BASE, original as *const () as usize).into_iter().collect(),
        nested: Vec::new(),
        spent: Default::default(),
        is_busy: false,
        moved: false,
        blocks: BTreeSet::new(),
    }));
    ties::open(BASE)?;
    while let Some(Line::Game(seed, moved)) = lines.get(with(|player| player.at)) {
        with(|player| {
            player.at += 1;
            player.was_loaded = true;
            player.moved = *moved;
            writeln!(player.text, "game {seed}").unwrap();
        });
        collector_primitives::world_lifetime::invalidate();
        if *moved {
            engine_sites::with_postern_1_20_2(go);
        } else {
            go();
        }
    }
    with(|player| {
        eprintln!("cost clock {CLOCKED} {} 0 0", clock_alone());
        for (name, sum) in ["hooks", "first", "quiet", "busy"].iter().zip(player.spent) {
            eprintln!("cost {name} {} {} {} {}", sum.times, sum.ns, sum.allocations, sum.bytes);
        }
        std::fs::write(out, &player.text)
    })?;
    Ok(())
}
