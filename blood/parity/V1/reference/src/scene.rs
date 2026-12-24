use crate::{cases::{Exporter, new_store, put_definitions}, form::{END, HOUR, Out, RESUME, RUN, Steps}, writers::{choose, uses}};
use recorder_derive_framework::framework::{Definitions, definitions::Definition};
use replay_columnar::{manifest::Status, state::Kind, store::{Store, Value}, unit::Discard};
use replay_data::rows::TableId;
use std::{collections::{HashMap, HashSet}, io};

enum Cell {
    Unrecorded,
    Missing,
    Number(u64),
    Text(Vec<u8>),
    List(Vec<u8>),
}

enum Change {
    Row(TableId, u128, Vec<(usize, Cell)>),
    Gone(TableId, u128),
}

#[derive(Clone)]
enum Stand {
    Complete,
    Truncated(u32),
    Unavailable(String),
    NotRecorded,
}

fn words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted, mut depth) = (Vec::new(), String::new(), false, 0);
    for letter in line.chars() {
        match letter {
            '"' => quoted = !quoted,
            '{' | '(' | '[' if !quoted => depth += 1,
            '}' | ')' | ']' if !quoted => depth -= 1,
            '#' if !quoted && word.is_empty() => break,
            _ => {}
        }
        if letter == ' ' && !quoted && depth == 0 {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        } else {
            word.push(letter);
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

fn table(name: &str) -> Option<TableId> {
    TableId::ALL.into_iter().find(|table| format!("{table:?}") == name)
}

fn number(word: &str) -> i128 {
    let value = |part: &str| part.parse::<i128>().unwrap_or_else(|_| table(part).unwrap_or_else(|| panic!("no number: {word}")).index() as i128);
    word.split('+').map(|part| part.split_once('@').map_or_else(|| value(part), |(part, places)| value(part) << places.parse::<u32>().unwrap())).sum()
}

fn cell(word: &str) -> Cell {
    let inside = |end: char| word[1..].strip_suffix(end).unwrap_or_else(|| panic!("no end: {word}"));
    let numbers = |end: char| inside(end).split_whitespace().map(number).collect::<Vec<i128>>();
    match word.as_bytes()[0] {
        b'?' => Cell::Unrecorded,
        b'-' if word.len() == 1 => Cell::Missing,
        b'"' => Cell::Text(inside('"').as_bytes().to_vec()),
        b'{' => Cell::List(numbers('}').into_iter().flat_map(|one| (one as u64).to_le_bytes()).collect()),
        b'(' => Cell::List(numbers(')').into_iter().flat_map(|one| (one as u32).to_le_bytes()).collect()),
        b'[' => Cell::List(inside(']').split_whitespace().map(|pair| u8::from_str_radix(pair, 16).unwrap()).collect()),
        _ => Cell::Number(number(word) as u64),
    }
}

fn stand(words: &[String]) -> Stand {
    match words[0].as_str() {
        "complete" => Stand::Complete,
        "missing" => Stand::Truncated(words[1].parse().unwrap()),
        "unavailable" => Stand::Unavailable(words[1].trim_matches('"').to_owned()),
        "unrecorded" => Stand::NotRecorded,
        other => panic!("no standing {other}"),
    }
}

fn put(store: &mut Store, at: usize, slot: u32, column: usize, cell: &Cell) -> io::Result<()> {
    let value = match cell {
        Cell::Unrecorded => Value::Unrecorded,
        Cell::Missing => Value::Missing,
        Cell::Number(bits) => Value::Number(*bits),
        Cell::Text(text) => {
            let id = store.intern(text)?;
            Value::Text(id)
        }
        Cell::List(bytes) => Value::List(bytes),
    };
    store.table(at)?.put_value(slot, column, value)
}

fn unsaid(kind: Kind) -> Cell {
    match kind {
        Kind::OptionalI32 | Kind::OptionalU32 | Kind::OptionalI64 | Kind::OptionalU64 => Cell::Missing,
        Kind::Bytes => Cell::Text(Vec::new()),
        Kind::U32List | Kind::U64List => Cell::List(Vec::new()),
        Kind::Opaque => Cell::Unrecorded,
        _ => Cell::Number(0),
    }
}

struct Scene {
    steps: Steps,
    store: Store,
    exporter: Exporter,
    inputs: Vec<TableId>,
    stands: HashMap<TableId, Stand>,
    next: i32,
    open: Option<(HashSet<TableId>, Vec<Change>)>,
}

impl Scene {
    fn close(&mut self) -> io::Result<()> {
        let Some((unread, changes)) = self.open.take() else { return Ok(()) };
        let hour = self.next;
        self.next += 1;
        self.store.begin_hour(hour, &[])?;
        for &table in &self.inputs {
            let status = match self.stands.get(&table).cloned().unwrap_or(Stand::Complete) {
                Stand::Complete => Status::Complete,
                Stand::Truncated(missing) => Status::Truncated { missing },
                Stand::Unavailable(why) => Status::Unavailable { reason: self.store.intern(why.as_bytes())? },
                Stand::NotRecorded => Status::NotRecorded,
            };
            let read = !unread.contains(&table);
            let sampled = if read { Some(hour) } else { self.store.view(table.index()).sampled_at() };
            let named = changes.iter().any(|change| matches!(change, Change::Row(of, ..) | Change::Gone(of, _) if *of == table));
            self.store.status(table.index(), status, read, sampled, named)?;
        }
        for change in &changes {
            let (table, key) = match change {
                Change::Row(table, key, _) | Change::Gone(table, key) => (*table, *key),
            };
            assert!(self.inputs.contains(&table), "{table:?} is no input");
            let at = table.index();
            let held = self.store.table(at)?.slot(key);
            let Change::Row(_, _, cells) = change else {
                self.store.table(at)?.delete(held.unwrap_or_else(|| panic!("{table:?} has no row {key:x} to go")))?;
                continue;
            };
            let slot = match held {
                Some(slot) => slot,
                None => {
                    let slot = self.store.table(at)?.insert(key)?;
                    let kinds = self.store.kinds(at).to_vec();
                    for (column, kind) in kinds.into_iter().enumerate() {
                        put(&mut self.store, at, slot, column, &unsaid(kind))?;
                    }
                    slot
                }
            };
            for (column, cell) in cells {
                put(&mut self.store, at, slot, *column, cell)?;
            }
        }
        self.store.settle();
        let mut body = Out::default();
        for &table in &self.inputs {
            self.exporter.table(&mut body, &self.store, table, hour);
        }
        self.store.end_hour(&mut Discard)?;
        let mut out = Out::default();
        out.i32(hour);
        let fresh = self.exporter.take_fresh();
        out.u32(fresh.len() as u32);
        fresh.iter().for_each(|text| out.framed(text));
        out.u32(self.inputs.len() as u32);
        out.0.extend_from_slice(&body.0);
        self.steps.put(HOUR, &out)
    }
}

pub fn write(path: &str, case: &str) -> io::Result<()> {
    let text = std::fs::read_to_string(path)?;
    let lines: Vec<Vec<String>> = text.lines().map(words).filter(|words| !words.is_empty()).collect();
    assert_eq!(lines[0][0], "writers", "a scene begins with its writers");
    let chosen = choose(Some(&lines[0][1]));
    let wanted = uses(&chosen.names);
    let mut definitions = Definitions::absent("the scene does not tell it");
    let mut told = 0;
    for line in lines.iter().filter(|line| line[0] == "define") {
        let define = wanted.iter().find_map(|definition| match definition {
            Definition::Define(define) if define.section == line[1] && define.name == line[2] => Some(*define),
            _ => None,
        });
        definitions = definitions.with_define(define.unwrap_or_else(|| panic!("nobody asks for {line:?}")), Ok(number(&line[3]) as i64));
        told += 1;
    }
    let mut steps = Steps::create(case)?;
    let mut head = Out::default();
    head.u32(chosen.names.len() as u32);
    chosen.names.iter().for_each(|name| head.framed(name.as_bytes()));
    put_definitions(&mut head, &definitions, &wanted);
    steps.put(0, &head)?;
    let mut scene = Scene { steps, store: new_store(), exporter: Exporter::new(), inputs: chosen.inputs.iter().copied().collect(), stands: HashMap::new(), next: 0, open: None };
    for line in &lines[1 + told..] {
        match line[0].as_str() {
            "run" => {
                scene.close()?;
                scene.next = line[2].parse().unwrap();
                scene.store.begin_run(scene.next);
                scene.exporter = Exporter::new();
                scene.stands.clear();
                let mut out = Out::default();
                out.u64(line[1].parse().unwrap());
                out.i32(scene.next);
                scene.steps.put(RUN, &out)?;
            }
            "hour" => {
                scene.close()?;
                if let Some(hour) = line.get(1) {
                    scene.next = hour.parse().unwrap();
                }
                scene.open = Some((HashSet::new(), Vec::new()));
            }
            "resume" => {
                scene.close()?;
                scene.steps.put(RESUME, &Out::default())?;
            }
            "unread" => {
                let unread: Vec<TableId> = if line[1] == "all" { scene.inputs.clone() } else { line[1..].iter().map(|name| table(name).unwrap()).collect() };
                scene.open.as_mut().unwrap().0.extend(unread);
            }
            name => {
                let id = table(name).unwrap_or_else(|| panic!("no table {name}"));
                if line[1] == "is" {
                    scene.stands.insert(id, stand(&line[2..]));
                    continue;
                }
                let key = number(&line[1]) as u128;
                let change = if line.get(2).is_some_and(|word| word == "gone") {
                    Change::Gone(id, key)
                } else {
                    Change::Row(id, key, line[2..].iter().map(|word| {
                        let (name, value) = word.split_once('=').unwrap_or_else(|| panic!("no value: {word}"));
                        let column = (0..id.schema().len()).find(|&column| id.field_name(column) == Some(name)).unwrap_or_else(|| panic!("{id:?} has no column {name}"));
                        (column, cell(value))
                    }).collect())
                };
                scene.open.as_mut().unwrap().1.push(change);
            }
        }
    }
    scene.close()?;
    scene.steps.put(END, &Out::default())?;
    scene.steps.finish()
}
