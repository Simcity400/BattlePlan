use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use recording_format::writer::cycle::{Layout, chained_body, layout_settled};
use recording_format::{
    Candidate, Cell, Class, CloseRules, Codec, ColumnKind, Evidence, FileWriter, Join, RecordingFile, Refresh, RunId, RunStart, Standing, StartReason, TableId, TableSpec,
};

const CLOCK: TableId = TableId::Recorded(0);
const STOCK: TableId = TableId::Recorded(200);
const LATE: TableId = TableId::Recorded(201);
const LOG: TableId = TableId::Recorded(202);
const TOLD: TableId = TableId::Recorded(474);

const FIRST: i32 = 1_000;
const YEAR: i32 = 8_760;
const LAST: i32 = FIRST + YEAR + 340;
const LOADED: i32 = FIRST + 7_500;
const DECLARED: i32 = FIRST + 5_003;

const HOURS: [(u32, &[i32]); 3] = [
    (
        1,
        &[
            1000, 1001, 1208, 1209, 1301, 1302, 2045, 2046, 3999, 4000, 4001, 4091, 4092, 4099, 4100, 6002, 6003, 6004, 7000, 7009, 7010, 9756, 9757, 9758, 9759, 9760, 9761, 9762, 9763, 9770, 9772, 9773, 10099, 10100,
        ],
    ),
    (2, &[8500, 8501, 8710, 8711, 8899]),
    (3, &[10101, 10250, 10291, 10292, 10399]),
];

type Writer = FileWriter<Vec<u8>>;

struct Tables {
    clock: u32,
    stock: u32,
    late: Option<u32>,
    log: u32,
    told: u32,
}

fn declare(writer: &mut Writer, run: RunId, start: RunStart, late: bool) -> io::Result<Tables> {
    let held = writer.begin_run(run, start)?;
    let clock = held.declare(TableSpec::state(CLOCK, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly); 20]));
    let fields = [(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Daily), (ColumnKind::Bytes, Class::Rare)];
    let stock = held.declare(TableSpec::state(STOCK, Refresh::Daily { slot: 5 }, true, &fields));
    let log = held.declare(TableSpec::log(LOG, &[ColumnKind::Number]));
    let told = held.declare(TableSpec::log(TOLD, &[ColumnKind::Number, ColumnKind::Bytes]));
    let late = late.then(|| held.declare(late_spec()));
    Ok(Tables { clock, stock, late, log, told })
}

fn late_spec() -> TableSpec {
    TableSpec::state(LATE, Refresh::Sliced, false, &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Rare)]).spatial()
}

fn play(writer: &mut Writer, run: RunId, tables: &Tables, hour: i32, apart: i64) {
    let held = writer.run(run).expect("the run is open");
    let lost = held.lexicon().id("the game had lost it");
    let loading = held.lexicon().id(if hour < FIRST + 7_000 { "the game was loading" } else { "the game was saving" });
    let at = i64::from(hour);

    let clock = held.state(tables.clock).expect("a state table");
    clock.standing(Standing::Complete);
    let row = clock.born(0);
    for field in 0..20u16 {
        let value = match field {
            0 => at,
            5..=17 => 100 * i64::from(field) + at / i64::from(field) + apart,
            _ => at / 1_000,
        };
        clock.set(row, field, Cell::number(value));
    }

    let stock = held.state(tables.stock).expect("a state table");
    stock.standing(match hour - FIRST {
        3_000..3_100 => Standing::Truncated { missing: 7 },
        6_000..6_010 => Standing::Unavailable(loading),
        YEAR..8_762 => Standing::Truncated { missing: 1 },
        8_770..8_773 => Standing::Withheld(lost),
        _ => Standing::Complete,
    });
    for key in 0..30i64 {
        let there = at >= i64::from(FIRST) + key * 97 && (at / 500 + key) % 11 != 0 && !(key == 3 && at > i64::from(FIRST) + 4_000);
        if !there {
            if let Some(row) = stock.ordinal(key as u128).filter(|&row| stock.is_alive(row)) {
                stock.died(row);
            }
            continue;
        }
        let row = stock.born(key as u128);
        stock.set(row, 0, Cell::number(at * (key + 1) + (at / 7) % 5 + apart));
        stock.set(row, 1, if (at / 24 + key) % 40 == 0 { Cell::Missing(lost) } else { Cell::number((at / 24) * 1_000 * key) });
        let name = format!("stock {key} of month {}{}", at / 720, "+".repeat((at / 720 % 4) as usize));
        stock.set(row, 2, Cell::bytes(name.as_bytes()));
        stock.read(row, (at + key) % 9 != 0);
    }

    if let Some(late) = tables.late {
        let late = held.state(late).expect("a state table");
        late.standing(Standing::Complete);
        for key in 0..5u32 {
            let row = late.born(u128::from(key) << 40);
            late.set(row, 0, Cell::number(at / (i64::from(key) + 1) + apart));
            late.set(row, 1, if key == 4 { Cell::Unrecorded } else { Cell::number(at / 2_000) });
        }
    }

    let log = held.log(tables.log).expect("a log table");
    log.standing(Standing::Complete);
    if hour % 31 == 0 {
        let row = log.born(at as u128 / 62, &[Cell::number(at * at)]);
        for (before, number) in [(4, -at), (7, 3 * at), (31, 7 - at)] {
            if row >= before && row % 3 == 0 {
                log.amend(row - before, 0, Cell::number(number));
            }
        }
    }

    let told = held.log(tables.told).expect("a log table");
    told.standing(Standing::Complete);
    if hour % 31 == 0 {
        let row = told.born(at as u128 / 62, &[Cell::number(at % 241), Cell::bytes(format!("entry of hour {hour}").as_bytes())]);
        for (before, number) in [(4, 242 + at % 7), (7, 249 + at % 3), (31, 252 + at % 4)] {
            if row >= before && row % 3 == 0 {
                told.amend(row - before, 0, Cell::number(number));
            }
        }
        if row >= 4 && row % 3 == 0 {
            told.amend(row - 1, 1, Cell::bytes(format!("told anew in hour {hour}").as_bytes()));
            told.amend(row - 4, 1, Cell::bytes(format!("told once more in hour {hour}").as_bytes()));
        }
    }
}

fn records(runs: &[(u32, u64, i32)]) -> Vec<u8> {
    fn item(out: &mut Vec<u8>, body: &[u8]) {
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
    }
    fn text(out: &mut Vec<u8>, text: &str) {
        item(out, text.as_bytes());
    }
    fn varint(out: &mut Vec<u8>, mut value: u64) {
        while value >= 0x80 {
            out.push(value as u8 | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }
    let mut session = Vec::new();
    session.extend_from_slice(&1u64.to_le_bytes());
    session.extend_from_slice(&[0; 20]);
    session.extend_from_slice(&[0, 0]);
    text(&mut session, "1.0");
    session.extend_from_slice(&[7; 72]);
    session.extend_from_slice(&[0; 8]);
    session.extend_from_slice(&1u32.to_le_bytes());
    text(&mut session, "english");
    let mut body = b"H4CR\x01\x00".to_vec();
    body.extend_from_slice(&1u32.to_le_bytes());
    item(&mut body, &session);
    body.extend_from_slice(&(runs.len() as u32).to_le_bytes());
    for &(_, branch, first) in runs {
        let mut start = Vec::new();
        start.extend_from_slice(&branch.to_le_bytes());
        start.extend_from_slice(&1u64.to_le_bytes());
        start.push(0);
        start.extend_from_slice(&first.to_le_bytes());
        start.push(0);
        start.push(u8::from(branch != 1));
        item(&mut body, &start);
    }
    for _ in 0..5 {
        body.extend_from_slice(&0u32.to_le_bytes());
    }
    let mut chunk = Vec::new();
    varint(&mut chunk, body.len() as u64);
    chunk.extend_from_slice(&body);
    varint(&mut chunk, runs.len() as u64);
    for &(run, branch, first) in runs {
        varint(&mut chunk, u64::from(run));
        varint(&mut chunk, branch);
        chunk.push(0);
        varint(&mut chunk, u64::from(first as u32));
    }
    chunk
}

struct Commits(Vec<u64>);

impl Commits {
    fn note(&mut self, writer: &Writer) {
        let length = writer.sink().len() as u64;
        if self.0.last() != Some(&length) {
            self.0.push(length);
        }
    }
}

fn main() -> io::Result<()> {
    let folder = PathBuf::from(std::env::args().nth(1).ok_or_else(|| io::Error::other("a folder is needed"))?);
    std::fs::create_dir_all(&folder)?;
    let mut writer = FileWriter::create(Vec::new())?.with_codec(Codec::Zstd).with_rules(CloseRules::LIVE);
    let mut commits = Commits(Vec::new());

    writer.fact("made up", 3, b"facts that nobody needs")?;
    let (first, loaded, third) = (RunId(1), RunId(2), RunId(3));
    let start = RunStart { first: FIRST, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None };
    let mut tables = declare(&mut writer, first, start, false)?;
    writer.named("recorder.records", &chained_body(None, &records(&[(1, 1, FIRST)])))?;
    for hour in FIRST..=LAST {
        if hour == DECLARED {
            tables.late = Some(writer.run(first).expect("the run is open").declare(late_spec()));
        }
        play(&mut writer, first, &tables, hour, 0);
        writer.end_hour(first, hour)?;
        let past = hour - FIRST;
        if past == 0 || past % 720 == 0 || (YEAR - 3..YEAR + 16).contains(&past) || hour == DECLARED || past % 720 == 1 {
            writer.commit()?;
            commits.note(&writer);
        }
    }
    writer.finish_run(first)?;
    commits.note(&writer);

    let from_save = Join { parent: first, hour: LOADED, evidence: Evidence::Counters, carried: false };
    let start = RunStart { first: LOADED, reason: StartReason::Load, join: Some(from_save), candidates: Vec::new(), branch: Some(2), loaded: Some(LOADED) };
    let tables = declare(&mut writer, loaded, start, true)?;
    writer.named("recorder.records", &chained_body(None, &records(&[(1, 1, FIRST), (2, 2, LOADED)])))?;
    for hour in LOADED..LOADED + 400 {
        play(&mut writer, loaded, &tables, hour, 13);
        writer.end_hour(loaded, hour)?;
        if hour % 190 == 0 {
            writer.commit()?;
            commits.note(&writer);
        }
    }
    writer.finish_run(loaded)?;
    commits.note(&writer);

    let going_on = Join { parent: first, hour: LAST, evidence: Evidence::Unconfirmed, carried: true };
    let candidates = vec![
        Candidate { parent: first, hour: LAST, evidence: Evidence::Unconfirmed },
        Candidate { parent: loaded, hour: LOADED + 400, evidence: Evidence::Unrecorded },
    ];
    let start = RunStart { first: LAST, reason: StartReason::Load, join: Some(going_on), candidates, branch: Some(3), loaded: Some(LAST) };
    let tables = declare(&mut writer, third, start, true)?;
    writer.named("recorder.records", &chained_body(None, &records(&[(1, 1, FIRST), (2, 2, LOADED), (3, 3, LAST)])))?;
    for hour in LAST..LAST + 300 {
        play(&mut writer, third, &tables, hour, 0);
        writer.end_hour(third, hour)?;
        if hour % 60 == 0 {
            writer.commit()?;
            commits.note(&writer);
        }
    }
    writer.commit()?;
    commits.note(&writer);

    std::fs::write(folder.join("following.recording"), writer.sink())?;
    let lines: String = commits.0.iter().map(|length| format!("{length}\n")).collect();
    std::fs::write(folder.join("following.commits"), lines)?;
    let hours: String = HOURS.iter().flat_map(|(run, hours)| hours.iter().map(move |hour| format!("{run} {hour}\n"))).collect();
    std::fs::write(folder.join("following.hours"), hours)?;

    let from = writer.settled()?.from(true);
    let input = RecordingFile::open(Arc::new(writer.sink().clone())).map_err(io::Error::other)?;
    let how = Layout { codec: Codec::Zstd, budget: 8 << 20, threads: 1, chains: &[], pace: &|| true, spent: None };
    let image = layout_settled(&input, from, &how)?;
    if writer.install(image)?.is_none() || writer.settle(&[], 0)?.is_none() {
        return Err(io::Error::other("the recording was not laid anew"));
    }
    for hour in LAST + 300..LAST + 330 {
        play(&mut writer, third, &tables, hour, 0);
        writer.end_hour(third, hour)?;
    }
    writer.commit()?;
    std::fs::write(folder.join("rewritten.recording"), writer.sink())?;
    println!("{} commits, {} bytes, {} after the rewrite", commits.0.len(), commits.0.last().unwrap_or(&0), writer.sink().len());
    Ok(())
}
