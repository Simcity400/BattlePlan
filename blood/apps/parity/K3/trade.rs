use collector_ledger_tables::market::{Captured, TABLES};
use collector_observers::market_changes::{self as producer, held, played};
use collector_projection::projection::{Projection, ProjectionScratch};
use engine_native::{ccountry, cgame_state};
use engine_native_memory::{cpdx_array::Array, memory::LiveMemory, read};
use engine_production::{cpurchase_contract as contract, market_contract_manager as manager};
use replay_data::rows::{CountryMarketRow, LendLeaseAgreementRow, MarketContractTermsRow, MarketEventRow, MarketPool, MarketPriceLevel, MarketSubsidy, TableRows};
use replay_frame::frame::{FrameDecoder, FrameEncoder, FrameInput, Metrics, TableView};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::RefCell,
    collections::BTreeMap,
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

unsafe extern "system" {
    fn VirtualAlloc(at: usize, bytes: usize, how: u32, access: u32) -> usize;
}

enum Line {
    Game(u64, bool),
    Pages(usize, usize),
    Write(usize, Vec<u8>),
    Call(usize, [usize; 6]),
    End(usize),
    Fuel(bool, usize, usize),
    Variable(usize),
    Unknown,
    Reset(usize),
    Look { hour: i32, forced: bool, lost: bool, branch: u64 },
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
            "C" => {
                let mut args = [0; 6];
                for (arg, word) in args.iter_mut().zip(&words[2..]) {
                    *arg = hex(word)?;
                }
                Line::Call(words[1].parse()?, args)
            }
            "E" => Line::End(hex(words[1])?),
            "F" => Line::Fuel(words[1] == "1", hex(words[2])?, hex(words[3])?),
            "V" => Line::Variable(hex(words[1])?),
            "U" => Line::Unknown,
            "R" => Line::Reset(hex(words[1])?),
            "B" => Line::Look { hour: words[1].parse()?, forced: words[2] == "1", lost: words[3] == "1", branch: words[4].parse()? },
            other => return Err(format!("a line that begins with {other}").into()),
        });
    }
    Ok(lines)
}

type Shown = BTreeMap<u128, String>;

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
    lines: &'static [Line],
    at: usize,
    text: String,
    encoder: FrameEncoder,
    decoder: FrameDecoder,
    scratch: ProjectionScratch,
    last: Option<(i32, u64)>,
    shown: [Shown; 3],
    nested: Vec<u64>,
    spent: [Spent; 4],
    is_busy: bool,
    blocks: std::collections::BTreeSet<usize>,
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
            Line::Call(site, args) => {
                hooked(|| {
                    unsafe { played::call(*site, *args) };
                });
            }
            Line::End(result) => return *result,
            Line::Fuel(lost, rsi, rax) => hooked(|| unsafe { played::fuel(*lost, *rsi, *rax) }),
            Line::Variable(address) => drop(producer::variable_write(*address)),
            Line::Unknown => producer::variables_uncertified(),
            Line::Reset(country) => hooked(|| {
                played::reset(*country, || {
                    game_goes_on();
                })
            }),
            Line::Look { hour, forced, lost, branch } => look(*hour, *forced, *lost, *branch),
        }
    }
}

fn look_at_market(memory: &LiveMemory, state: usize) {
    let owned = read::<u64>(memory, state + cgame_state::MARKET_MANAGER).filter(|&at| at != 0).and_then(|at| Array::read(memory, at as usize + manager::OWNED_CONTRACTS, 8));
    if let Some(owned) = owned {
        let mut complete = true;
        for index in 0..owned.count {
            let pointer = owned.element(index, 8).and_then(|at| read::<u64>(memory, at)).filter(|&at| at != 0).map(|at| at as usize);
            let known = pointer.and_then(|at| Some((at, read::<u64>(memory, at + contract::ID_TYPE)?, read::<u32>(memory, at + contract::SELLER)?)));
            match known {
                Some((at, id, seller)) => held::seed_contract(memory, BASE, at, id, seller),
                None => complete = false,
            }
        }
        held::finish_contract_seed(complete);
    } else {
        held::finish_contract_seed(false);
    }
    let mut complete = false;
    if let Ok(countries) = ccountry::Reader::new(memory, BASE, state) {
        complete = true;
        for slot in 1..countries.count() {
            match countries.at(slot) {
                Ok(Some(country)) => held::discover_country(memory, BASE, state, country, 0),
                Ok(None) => {}
                Err(_) => {
                    complete = false;
                    break;
                }
            }
        }
    }
    held::finish_seed(complete);
    held::recover_contracts(memory, BASE, state);
}

fn look(hour: i32, forced: bool, lost: bool, branch: u64) {
    let memory = unsafe { LiveMemory::new() };
    let state = read::<u64>(&memory, engine_sites::at(BASE, cgame_state::SINGLETON_RVA).unwrap()).unwrap() as usize;
    let continuous = with(|player| player.last.replace((hour, branch)) == Some((hour - 1, branch)));
    let (began, before) = (Instant::now(), heap());
    unsafe {
        collector_hooks::watch_registry::with_quiescent_growth(|| {
            producer::boundary(Some(cgame_state::Clock { hour, campaign_id: branch, ..Default::default() }), forced || !continuous);
        });
    }
    look_at_market(&memory, state);
    let mut pack = Captured::vacant();
    unsafe { pack.capture(&memory, BASE, state, hour, forced || !continuous) };
    with(|player| {
        if !continuous {
            player.encoder = FrameEncoder::new();
            player.decoder = FrameDecoder::for_tables(&TABLES);
        }
        let Player { encoder, decoder, scratch, text, shown, .. } = player;
        let mut projection = Projection::new(encoder, branch, hour, forced, scratch);
        let inputs = pack.table_inputs(Some(&mut projection));
        let (spent, after) = (began.elapsed().as_nanos() as u64, heap());
        if lost {
            writeln!(text, "hour {hour} lost").unwrap();
            player.encoder = FrameEncoder::new();
            player.decoder = FrameDecoder::for_tables(&TABLES);
            unsafe { producer::lost_drain() };
            return;
        }
        let kind = if !continuous { FIRST } else if std::mem::take(&mut player.is_busy) { BUSY } else { QUIET };
        let sum = &mut player.spent[kind];
        (sum.times, sum.ns) = (sum.times + 1, sum.ns + spent);
        (sum.allocations, sum.bytes) = (sum.allocations + after.0 - before.0, sum.bytes + after.1 - before.1);
        let mut frame = FrameInput {
            branch,
            hour,
            tables: std::array::from_fn(|_| TableView::Unavailable { reason: "unrelated table".into() }.into()),
            metrics: Metrics::default(),
        };
        for (table, input) in TABLES.into_iter().zip(inputs) {
            frame.tables[table.index()] = input;
        }
        let wire = encoder.encode_bytes(frame, false).unwrap();
        let decoded = decoder.apply(&wire.decode().unwrap()).unwrap();
        writeln!(text, "hour {hour}").unwrap();
        for (index, table) in TABLES.into_iter().enumerate() {
            let name = ["country", "contract", "agreement", "event"][index];
            match &*decoded.tables[table.index()] {
                TableView::Complete(rows) => push(text, name, rows, shown.get_mut(index)),
                TableView::Unavailable { reason } => writeln!(text, "{name} unavailable: {reason}").unwrap(),
                other => panic!("{name}: {other:?}"),
            }
        }
    });
}

fn push(text: &mut String, name: &str, rows: &TableRows, shown: Option<&mut Shown>) {
    let lines: Vec<(u128, String)> = match rows {
        TableRows::CountryMarket(rows) => rows.iter().map(|row| (u128::from(row.country), country(row))).collect(),
        TableRows::MarketContractTerms(rows) => rows.iter().map(|row| (u128::from(row.country) << 72 | u128::from(row.id) << 8 | u128::from(row.kind), terms(row))).collect(),
        TableRows::LendLeaseAgreements(rows) => rows.iter().map(|row| (u128::from(row.country) << 64 | u128::from(row.id), agreement(row))).collect(),
        TableRows::MarketEvents(rows) => {
            for row in rows.iter() {
                writeln!(text, "event {}", event(row)).unwrap();
            }
            return;
        }
        _ => panic!("another table"),
    };
    let shown = shown.expect("a table that stands");
    let gone: Vec<u128> = shown.keys().copied().filter(|key| !lines.iter().any(|(own, _)| own == key)).collect();
    for key in gone {
        writeln!(text, "{name} gone {:x}:{:016x}", (key >> 64) as u64, key as u64).unwrap();
        shown.remove(&key);
    }
    for (key, line) in lines {
        if shown.get(&key) != Some(&line) {
            writeln!(text, "{name} {line}").unwrap();
            shown.insert(key, line);
        }
    }
}
fn plain(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| if (0x21..0x7f).contains(&byte) && byte != 0x25 { char::from(byte).to_string() } else { format!("%{byte:02x}") }).collect()
}
fn pool(of: &MarketPool) -> String {
    let mut text = String::from(if of.allow_zero { "0(" } else { "(" });
    for item in &of.items {
        write!(text, " {:x}={}", item.variant, item.amount_raw).unwrap();
    }
    text + ")"
}
fn levels(of: &[MarketPriceLevel]) -> String {
    let mut text = String::from("(");
    for one in of {
        write!(text, " {:x}={}", one.variant, one.level).unwrap();
    }
    text + ")"
}
fn subsidies(of: &[MarketSubsidy]) -> String {
    let mut text = String::from("(");
    for one in of {
        write!(text, " {}/{}/{}/{}", one.cic_raw, one.archetype, one.kind, plain(&one.trigger)).unwrap();
        for target in &one.targets {
            write!(text, ",{target}").unwrap();
        }
    }
    text + ")"
}
fn country(row: &CountryMarketRow) -> String {
    format!("{} stock {} prices {} subsidies {} {} options {} false false", row.country, pool(&row.inventory), levels(&row.prices), subsidies(&row.subsidies), row.subsidy_total_raw, row.auto_send_market_access)
}
fn terms(row: &MarketContractTermsRow) -> String {
    let mut text = format!(
        "{}/{:x}/{} to {} speed {} equipment {} prices {} levels {} subsidies {}",
        row.country, row.id, row.kind, row.buyer, row.speed, pool(&row.equipment), pool(&row.prices), levels(&row.price_levels), subsidies(&row.subsidies)
    );
    let now = &row.runtime;
    write!(text, " route {} {} {} {} {} days {}", pool(&now.route_equipment), now.route_length, now.route_type, now.route_request, now.route_sunk_convoys_raw, now.period_days).unwrap();
    write!(text, " meta {} {} {}", now.meta_cic_raw, now.meta_convoys_raw, now.meta_efficiency_raw).unwrap();
    write!(text, " history {} {} {} state {}", now.history_factory_raw, now.history_equipment_raw, now.history_collected_raw, row.variable_state).unwrap();
    for one in row.variables.iter() {
        write!(text, " {}={}", plain(&one.name), one.amount_raw).unwrap();
    }
    text
}
fn agreement(row: &LendLeaseAgreementRow) -> String {
    format!(
        "{}/{:x} to {} revision {} since {} last {} monthly {} share {} once {} delivered {} sunk {} fuel {} {} {} {} {}",
        row.country, row.id, row.receiver, row.revision, row.active_since, row.last_delivery, pool(&row.monthly), pool(&row.percentage), pool(&row.once), pool(&row.delivered), pool(&row.sunk),
        row.fuel_daily_raw, row.fuel_percentage_raw, row.fuel_sent_raw, row.fuel_sunk_raw, row.last_fuel_delivered_raw
    )
}
fn event(row: &MarketEventRow) -> String {
    format!(
        "{} number {} hour {} of {:x} {} to {} kind {} mode {} ordinal {} variant {:x} amount {} {} date {} flags {} total {} {}",
        row.id, row.occurrence, row.hour, row.agreement, row.country, row.receiver, row.kind, row.mode, row.ordinal, row.variant, row.amount_raw, row.auxiliary_raw, row.date, row.flags, row.total_raw, row.lost_total_raw
    )
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [script, out] = args.as_slice() else { return Err("trade SCRIPT OUT".into()) };
    let lines: &'static [Line] = parse(&std::fs::read_to_string(script)?)?.leak();
    let _session = unsafe { producer::test_support::Session::new() };
    unsafe { producer::presize(4096, 4096) };
    PLAYER.set(Some(Player {
        lines,
        at: 0,
        text: String::new(),
        encoder: FrameEncoder::new(),
        decoder: FrameDecoder::for_tables(&TABLES),
        scratch: ProjectionScratch::default(),
        last: None,
        shown: Default::default(),
        nested: Vec::new(),
        spent: Default::default(),
        is_busy: false,
        blocks: Default::default(),
    }));
    while let Some(Line::Game(seed, postern)) = lines.get(with(|player| player.at)) {
        with(|player| {
            player.at += 1;
            player.last = None;
            player.shown = Default::default();
            writeln!(player.text, "game {seed}").unwrap();
        });
        played::start(BASE, original as *const () as usize);
        if *postern {
            engine_sites::with_postern_1_20_2(go);
        } else {
            go();
        }
    }
    with(|player| {
        for (name, sum) in ["hooks", "first", "quiet", "busy"].iter().zip(player.spent) {
            eprintln!("cost {name} {} {} {} {}", sum.times, sum.ns, sum.allocations, sum.bytes);
        }
        std::fs::write(out, &player.text)
    })?;
    Ok(())
}
