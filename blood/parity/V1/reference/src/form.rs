use replay_columnar::{manifest::Status, store::{Store, Value}};
use std::{fs::File, io::{self, BufReader, BufWriter, Read, Write}};

pub const RUN: u8 = 1;
pub const HOUR: u8 = 2;
pub const RESUME: u8 = 3;
pub const END: u8 = 4;
pub const DEFINE: u8 = 5;

pub const PLAIN: u32 = 1 << 31;

#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    Unrecorded,
    Missing,
    Number(u64),
    Text(Vec<u8>),
    List(Vec<u8>),
}

impl Held {
    pub fn of(value: Value<'_>, store: &Store) -> Held {
        match value {
            Value::Unrecorded => Held::Unrecorded,
            Value::Missing => Held::Missing,
            Value::Number(bits) => Held::Number(bits),
            Value::Text(id) => Held::Text(store.strings().get(id).expect("a text the store holds").to_vec()),
            Value::List(bytes) => Held::List(bytes.to_vec()),
        }
    }

    pub fn put(&self, out: &mut Out) {
        match self {
            Held::Unrecorded => out.u8(0),
            Held::Missing => out.u8(1),
            Held::Number(bits) => {
                out.u8(2);
                out.u64(*bits);
            }
            Held::Text(text) => {
                out.u8(3);
                out.framed(text);
            }
            Held::List(bytes) => {
                out.u8(4);
                out.framed(bytes);
            }
        }
    }

    pub fn shown(&self) -> String {
        match self {
            Held::Unrecorded => "?".to_owned(),
            Held::Missing => "-".to_owned(),
            Held::Number(bits) => (*bits as i64).to_string(),
            Held::Text(text) => format!("'{}'", String::from_utf8_lossy(text)),
            Held::List(bytes) => format!("[{}]", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>()),
        }
    }
}

#[derive(Default)]
pub struct Out(pub Vec<u8>);

impl Out {
    pub fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    pub fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn i32(&mut self, value: i32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn key(&mut self, value: u128) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn framed(&mut self, bytes: &[u8]) {
        self.u32(bytes.len() as u32);
        self.0.extend_from_slice(bytes);
    }

    pub fn digest(&self) -> u64 {
        self.0.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
    }
}

pub struct In<'a>(pub &'a [u8]);

impl<'a> In<'a> {
    pub fn raw(&mut self, count: usize) -> &'a [u8] {
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        taken
    }

    pub fn u8(&mut self) -> u8 {
        self.raw(1)[0]
    }

    pub fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.raw(4).try_into().unwrap())
    }

    pub fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.raw(8).try_into().unwrap())
    }

    pub fn i32(&mut self) -> i32 {
        self.u32() as i32
    }

    pub fn key(&mut self) -> u128 {
        u128::from_le_bytes(self.raw(16).try_into().unwrap())
    }

    pub fn framed(&mut self) -> &'a [u8] {
        let count = self.u32() as usize;
        self.raw(count)
    }

    pub fn value(&mut self) -> Value<'a> {
        match self.u8() {
            0 => Value::Unrecorded,
            1 => Value::Missing,
            2 => Value::Number(self.u64()),
            3 => Value::Text(self.u32()),
            _ => Value::List(self.framed()),
        }
    }

    pub fn status(&mut self) -> Status {
        let (kind, number) = (self.u8(), self.u32());
        match kind {
            0 => Status::NotRecorded,
            1 => Status::Complete,
            2 => Status::Truncated { missing: number },
            _ => Status::Unavailable { reason: number },
        }
    }
}

pub struct Steps {
    file: BufWriter<File>,
    pub bytes: u64,
}

impl Steps {
    pub fn create(path: &str) -> io::Result<Steps> {
        Ok(Steps { file: BufWriter::with_capacity(1 << 20, File::create(path)?), bytes: 0 })
    }

    pub fn put(&mut self, kind: u8, body: &Out) -> io::Result<()> {
        self.bytes += body.0.len() as u64 + 5;
        self.file.write_all(&[kind])?;
        self.file.write_all(&(body.0.len() as u32).to_le_bytes())?;
        self.file.write_all(&body.0)
    }

    pub fn finish(mut self) -> io::Result<()> {
        self.file.flush()
    }
}

pub struct StepsIn(BufReader<File>);

impl StepsIn {
    pub fn open(path: &str) -> io::Result<StepsIn> {
        Ok(StepsIn(BufReader::with_capacity(1 << 20, File::open(path)?)))
    }

    pub fn next(&mut self, body: &mut Vec<u8>) -> io::Result<u8> {
        let mut head = [0; 5];
        self.0.read_exact(&mut head)?;
        body.resize(u32::from_le_bytes(head[1..].try_into().unwrap()) as usize, 0);
        self.0.read_exact(body)?;
        Ok(head[0])
    }
}
