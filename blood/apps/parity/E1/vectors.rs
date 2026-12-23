use engine_dlc::cdlc_manager as dlc;
use engine_native_memory::{
    Memory, capture_text::{Owned, Value}, cpdx_array::{self, Array},
    memory::{Gathered, RecordField, RecordLayout, SliceMemory, gather_records, packed_fields, packed_map, packed_stride, postern_fields},
    msvc_string::{self, Descriptor, Literal, Text}, msvc_tree_node, pdx_robin_hood_table as table, read,
    read_plan::{Control, Hint, Outcome as End, PreparedPlan, Read},
    walk::{self, Buffer, Outcome},
};
use std::fmt::Write as _;

const BASE: usize = 0x1_0000;

struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 { self.next() % n }
    fn one_in(&mut self, n: u64) -> bool { self.below(n) == 0 }
}

struct World { bytes: Vec<u8>, globals: Vec<(usize, u64)> }
impl Memory for World {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        for (at, value) in &self.globals {
            if *at == address && to.len() == 8 { to.copy_from_slice(&value.to_le_bytes()); return true; }
        }
        SliceMemory { base: BASE, bytes: &self.bytes }.copy(address, to)
    }
}
impl World {
    fn room(&mut self, len: usize) -> usize {
        while self.bytes.len() % 8 != 0 { self.bytes.push(0) }
        let at = self.bytes.len(); self.bytes.resize(at + len, 0); at
    }
    fn u64(&mut self, at: usize, v: u64) { self.bytes[at..at + 8].copy_from_slice(&v.to_le_bytes()) }
    fn u32(&mut self, at: usize, v: u32) { self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes()) }
    fn text(&mut self, at: usize, text: &[u8]) {
        if text.len() <= 15 { self.bytes[at..at + 16].fill(0); self.bytes[at..at + text.len()].copy_from_slice(text); self.u64(at + 24, 15) }
        else { let heap = self.room(text.len() + 1); self.bytes[heap..heap + text.len()].copy_from_slice(text); self.u64(at, (BASE + heap) as u64); self.u64(at + 24, (text.len() + text.len() / 2) as u64) }
        self.u64(at + 16, text.len() as u64);
    }
    fn damage(&mut self, r: &mut Random, from: usize) {
        if !r.one_in(3) { return }
        for _ in 0..1 + r.below(2) {
            let len = self.bytes.len(); if from >= len { return }
            let at = from + r.below((len - from) as u64) as usize;
            match r.below(6) {
                0 => self.bytes[at] = r.next() as u8,
                1 => self.bytes[at] ^= 1 << r.below(8),
                2 => { let word = at & !7; if word + 8 <= len { let v = BASE as u64 + r.below(len as u64); self.u64(word, v) } }
                3 => { let word = at & !7; if word + 8 <= len { self.u64(word, 0) } }
                4 => { let word = at & !7; if word + 8 <= len { let v = u64::MAX - r.below(40); self.u64(word, v) } }
                _ => self.bytes.truncate(at),
            }
        }
    }
}
fn random_text(r: &mut Random) -> Vec<u8> {
    let len = match r.below(8) { 0 => 0, 1 => 15, 2 => 16, 3 => 255 + r.below(3), 4 => 60 + r.below(10), 5 => 4090 + r.below(12), _ => r.below(40) };
    (0..len).map(|_| if r.one_in(40) { r.next() as u8 } else { b'A' + r.below(26) as u8 }).collect()
}

fn hex(bytes: &[u8]) -> String { let mut s = String::new(); for b in bytes { write!(s, "{b:02x}").unwrap() } s }
fn or<T>(r: Result<T, &'static str>, f: impl FnOnce(T) -> String) -> String { match r { Ok(v) => f(v), Err(why) => format!("!{why}") } }
fn array(a: Option<Array>) -> String { a.map_or("none".into(), |a| format!("{:x}+{}", a.data, a.count)) }

struct Cases { bytes: Vec<u8>, answers: String }
impl Cases {
    fn put(&mut self, kind: u8, world: &World, numbers: &[u64], blobs: &[&[u8]], answer: String) {
        self.bytes.push(kind);
        let mut n = |v: u64| self.bytes.extend_from_slice(&v.to_le_bytes());
        n(numbers.len() as u64); for v in numbers { n(*v) }
        n(world.globals.len() as u64); for (at, v) in &world.globals { n(*at as u64); n(*v) }
        n(blobs.len() as u64 + 1);
        for b in std::iter::once(&world.bytes[..]).chain(blobs.iter().copied()) { self.bytes.extend_from_slice(&(b.len() as u64).to_le_bytes()); self.bytes.extend_from_slice(b); }
        assert!(!answer.contains('\n')); self.answers.push_str(&answer); self.answers.push('\n');
    }
}

fn lists(r: &mut Random, c: &mut Cases) {
    let mut w = World { bytes: vec![], globals: vec![] };
    let head = w.room(16); let count = match r.below(5) { 0 => 0, 1 => 60 + r.below(10), 2 => 1000 + r.below(60), _ => r.below(20) } as usize;
    let data = w.room(count * 8 + 8);
    w.u64(head, if count == 0 && r.one_in(2) { 0 } else { (BASE + data) as u64 }); w.u32(head + 8, (count as u32 + r.below(5) as u32).saturating_sub(1)); w.u32(head + 12, count as u32);
    for i in 0..count { let v = if r.one_in(5) { 0 } else { r.next() >> r.below(40) }; w.u64(data + i * 8, v) }
    w.damage(r, 0);
    let stride = [8u64, 4, 24, 0, 1 << 40][r.below(5) as usize] as usize;
    let (first, some, index) = (r.below(count as u64 + 3) as u32, r.below(count as u64 + 3) as u32, r.below(count as u64 + 2) as u32);
    let other = if r.one_in(6) { [8, 1 << 47, 1 << 61, 1 << 62, usize::MAX / 3][r.below(5) as usize] } else { stride };
    let a = Array::read(&w, BASE + head, stride);
    let mut s = array(a);
    if let Some(a) = a {
        write!(s, " {}", or(a.slice(first, some, other), |a| array(Some(a)))).unwrap();
        write!(s, " {}", a.element(index, other).map_or("none".into(), |v| format!("{v:x}"))).unwrap();
        if a.count < 100_000 {
            let mut out = vec![0u32; a.count as usize];
            write!(s, " {}", or(cpdx_array::copy_u32s(&w, a, &mut out, "numbers"), |()| format!("{out:?}").replace(' ', ""))).unwrap();
        }
        let mut seen = String::new();
        let end = cpdx_array::pointers(&w, a, "pointers", |i, p| { if seen.len() < 4000 { write!(seen, "{i}:{p:x},").unwrap() } if p & 0xff == 0x77 { return Err("stop") } Ok(()) });
        write!(s, " {seen}{}", or(end, |()| ".".into())).unwrap();
        let mut rows = Vec::new();
        let end = walk::pointers(&w, a, Buffer::Growing(&mut rows), |slot, p| if p & 0xff == 0x78 { Err("row") } else { Ok((slot, p)) });
        match end { Outcome::Rows { len } => write!(s, " {len}{}", rows[..len].iter().take(200).map(|(a, b)| format!("({a},{b:x})")).collect::<String>()).unwrap(), Outcome::Unavailable { reason } => write!(s, " !{reason}").unwrap(), Outcome::Truncated { .. } => panic!() }
    }
    c.put(1, &w, &[(BASE + head) as u64, stride as u64, first as u64, some as u64, index as u64, other as u64], &[], s);
}

fn texts(r: &mut Random, c: &mut Cases) {
    let mut w = World { bytes: vec![], globals: vec![] };
    let (a, b) = (w.room(32), w.room(32)); let one = random_text(r); let two = if r.one_in(2) { one.clone() } else { random_text(r) };
    w.text(a, &one); w.text(b, &two); w.damage(r, 0);
    let (pa, pb) = (BASE + a, BASE + b); let (start, some) = (r.below(one.len() as u64 + 2) as usize, r.below(20) as usize);
    compared(&w, pa, pb, start, some, c);
}
fn compared(w: &World, pa: usize, pb: usize, start: usize, some: usize, c: &mut Cases) {
    let mut s = or(Owned::read(w, pa, false), |t| hex(t.as_bytes()));
    write!(s, " {}", or(<Text<256> as Value>::read(w, pa, false), |t| hex(t.as_bytes()))).unwrap();
    let d = Descriptor::read(w, pa); let e = Descriptor::read(w, pb);
    write!(s, " {}", or(d, |d| {
        let mut chunk = vec![0; some]; let mut whole = vec![0; d.len.min(100_000)];
        format!("{} {:x?} {} {}", d.len, d.heap_payload(), or(d.copy_chunk(w, start, &mut chunk), |()| hex(&chunk)), or(d.copy(w, &mut whole), |()| hex(&whole)))
    })).unwrap();
    if let (Ok(d), Ok(e)) = (d, e) { write!(s, " {}", or(d.same_text(&e, w), |v| v.to_string())).unwrap() }
    let mut arena = b"held".to_vec(); let mut used = 4;
    let x = msvc_string::append(w, pa, &mut arena, &mut used); let y = msvc_string::append(w, pb, &mut arena, &mut used);
    write!(s, " {} {} {}", or(x, |(a, b)| format!("{a}+{b}")), or(y, |(a, b)| format!("{a}+{b}")), hex(&arena[..used])).unwrap();
    if let Some(h) = read::<[u8; 32]>(w, pa) { write!(s, " {:x?}", msvc_string::heap_span(&h)).unwrap() }
    match (Literal::read(w, pa), Literal::read(w, pb)) {
        (Ok(p), Ok(q)) => {
            write!(s, " {}", or(Literal::validate(w, [&p, &q]), |()| "valid".into())).unwrap();
            if p.len + q.len < 100_000 { let mut out = vec![0; p.len + q.len]; write!(s, " {}", or(Literal::copy_all(w, [&p, &q], &mut out), |()| hex(&out))).unwrap() }
        }
        (p, q) => write!(s, " {} {}", or(p, |p| p.len.to_string()), or(q, |q| q.len.to_string())).unwrap(),
    }
    c.put(2, w, &[pa as u64, pb as u64, start as u64, some as u64], &[], s);
}

fn tree(w: &mut World, r: &mut Random, count: usize, payload: usize) -> (usize, Vec<usize>) {
    let head = w.room(0x20 + payload); let nodes: Vec<usize> = (0..count).map(|_| w.room(0x20 + payload)).collect();
    fn build(w: &mut World, r: &mut Random, nodes: &[usize], parent: usize, head: usize) -> usize {
        if nodes.is_empty() { return head }
        let m = r.below(nodes.len() as u64) as usize; let n = nodes[m];
        let left = build(w, r, &nodes[..m], n, head); let right = build(w, r, &nodes[m + 1..], n, head);
        w.u64(n, (BASE + left) as u64); w.u64(n + 8, (BASE + parent) as u64); w.u64(n + 16, (BASE + right) as u64); n
    }
    let root = build(w, r, &nodes, head, head);
    w.bytes[head + 0x19] = 1;
    w.u64(head, (BASE + *nodes.first().unwrap_or(&head)) as u64); w.u64(head + 8, (BASE + root) as u64); w.u64(head + 16, (BASE + *nodes.last().unwrap_or(&head)) as u64);
    (head, nodes)
}
fn trees(r: &mut Random, c: &mut Cases) {
    let mut w = World { bytes: vec![], globals: vec![] };
    let map = w.room(16); let count = r.below(14) as usize; let (head, nodes) = tree(&mut w, r, count, 8);
    for (i, n) in nodes.iter().enumerate() { w.u64(n + 0x20, i as u64 * 3) }
    let off = |r: &mut Random| match r.below(24) { 0 => count as u64 + 1, 1 => count as u64 + 2, 2 | 3 => (count as u64).saturating_sub(1), 4 => u64::MAX / 8 + r.below(3), _ => count as u64 };
    let (declared, size) = (off(r), off(r));
    w.u64(map, (BASE + head) as u64); w.u64(map + 8, declared);
    w.damage(r, 0);
    walked(&w, head, size, map, c);
}
fn walked(w: &World, head: usize, size: u64, map: usize, c: &mut Cases) {
    let mut seen = String::new();
    let end = msvc_tree_node::walk_set(w, BASE + head, size, |e| format!("{e:?}"), |v| { write!(seen, "{v},").unwrap(); if v == 27 { Err("stop".to_string()) } else { Ok(()) } });
    let mut s = format!("{seen}{}", match end { Ok(()) => ".".into(), Err(e) => format!("!{e}") });
    match msvc_tree_node::Cursor::read(w, BASE, map) {
        Err(why) => write!(s, " !{why}").unwrap(),
        Ok(mut cursor) => { write!(s, " {} ", cursor.count()).unwrap(); loop { match cursor.next(w) { Ok(Some(p)) => write!(s, "{p:x},").unwrap(), Ok(None) => { s.push('.'); break } Err(why) => { write!(s, "!{why}").unwrap(); break } } } }
    }
    c.put(3, w, &[(BASE + head) as u64, size, (BASE + map) as u64], &[], s);
}

#[derive(Clone, Copy)]
enum Chain { LeftDown, RightDown, LeftBelowRight, FirstIsLast, ParentsBeside, Ring }
const CHAINS: [Chain; 6] = [Chain::LeftDown, Chain::RightDown, Chain::LeftBelowRight, Chain::FirstIsLast, Chain::ParentsBeside, Chain::Ring];
fn chain(w: &mut World, shape: Chain, count: usize, payload: usize) -> (usize, Vec<usize>) {
    let head = w.room(0x20 + payload); let n: Vec<usize> = (0..count).map(|_| w.room(0x20 + payload)).collect();
    let mut link = |from: usize, side: usize, to: usize| w.u64(from + side, (BASE + to) as u64);
    for &node in std::iter::once(&head).chain(&n) { for side in [0, 8, 16] { link(node, side, head) } }
    let (left, parent, right) = (0, 8, 16);
    for i in 1..count {
        let down = match shape { Chain::LeftDown => left, Chain::LeftBelowRight | Chain::Ring if i > 1 => left, _ => right };
        if !matches!(shape, Chain::ParentsBeside) || i > 1 { link(n[i - 1], down, n[i]); link(n[i], parent, n[i - 1]) }
    }
    link(head, parent, n[0]);
    let (first, last) = match shape { Chain::LeftDown => (n[count - 1], n[0]), Chain::RightDown => (n[0], n[count - 1]), Chain::LeftBelowRight | Chain::Ring => (n[0], n[1.min(count - 1)]), Chain::FirstIsLast | Chain::ParentsBeside => (n[count - 1], n[count - 1]) };
    if matches!(shape, Chain::ParentsBeside) { link(n[0], left, n[count - 1]) }
    if matches!(shape, Chain::Ring) && count > 1 { link(n[count - 1], left, n[1]); link(n[1], parent, n[count - 1]) }
    link(head, left, first); link(head, right, last);
    w.bytes[head + 0x19] = 1;
    (head, n)
}
fn chains(c: &mut Cases) {
    let mut w = World { bytes: vec![], globals: vec![] }; let at = w.room(16 + 32); w.u64(at, 20); w.u64(at + 8, 31); w.text(at + 16, b"beside it");
    compared(&w, BASE - 16, BASE + 16, 0, 4, c);
    for shape in CHAINS { for count in 1..7 { for declared in 0..8 {
        let mut w = World { bytes: vec![], globals: vec![] }; let map = w.room(16); let (head, nodes) = chain(&mut w, shape, count, 8);
        for (i, n) in nodes.iter().enumerate() { w.u64(n + 0x20, i as u64) }
        w.u64(map, (BASE + head) as u64); w.u64(map + 8, declared);
        walked(&w, head, declared, map, c);
        if declared < 6 {
            let mut w = World { bytes: vec![], globals: vec![] }; let manager = w.room(0x100); let (head, nodes) = chain(&mut w, shape, count, CONTENT);
            for offset in [0xa0, 0xb0] { w.u64(manager + offset, (BASE + head) as u64); w.u64(manager + offset + 8, declared) }
            for (i, n) in nodes.iter().enumerate() { w.text(n + 0x40 + 0x48, format!("mod/m{i}.mod").as_bytes()); w.text(n + 0x40 + 8, format!("Name {i}").as_bytes()) }
            deployed(w, manager, manager + 0x20, 0, c);
        }
    } } }
    for cut in (0x48..=0xc0).step_by(8) {
        let mut w = World { bytes: vec![], globals: vec![] }; let (head, _) = chain(&mut w, Chain::LeftDown, 1, CONTENT); let manager = w.room(cut);
        for offset in [0xa0, 0xb0] { if offset + 8 <= cut { w.u64(manager + offset, (BASE + head) as u64) } }
        for withheld in 0..3 { deployed(World { bytes: w.bytes.clone(), globals: vec![] }, manager, head + 0x40, withheld, c) }
    }
}

fn mix(v: u32) -> u32 { (v ^ (v >> 16)).wrapping_mul(0x045d_9f3b) }
fn hashes(r: &mut Random, c: &mut Cases) {
    let mut w = World { bytes: vec![], globals: vec![] };
    let t = w.room(24); let mask = (1usize << (2 + r.below(4))) - 1; let far = 4 + r.below(4) as usize; let span = mask + far + 1; let data = w.room(span * 24);
    let mut slots: Vec<Option<(u32, u8)>> = vec![None; span]; let mut size = 0u32;
    for _ in 0..r.below(mask as u64) {
        let mut key = r.below(1000) as u32; if slots.iter().flatten().any(|s| s.0 == key) { continue }
        let h = mix(mix(key)); let mut at = ((h ^ (h >> 16)) as usize) & mask; let mut d = 1u8;
        size += 1;
        loop { if at == span { size -= 1; break } match slots[at] { None => { slots[at] = Some((key, d)); break } Some((k, e)) if e < d => { slots[at] = Some((key, d)); key = k; d = e } _ => {} } at += 1; d += 1 }
    }
    for (i, s) in slots.iter().enumerate() { let at = data + i * 24; if let Some((k, d)) = s { w.bytes[at + 4] = *d; w.u32(at + 8, *k); w.u64(at + 16, 0x5000 + *k as u64) } else if r.one_in(3) { w.u64(at + 16, u64::MAX) } }
    let empty = r.one_in(12);
    w.u64(t, if empty { 0 } else { (BASE + data) as u64 }); w.u32(t + 8, if empty && r.one_in(2) { 0 } else { size }); w.u32(t + 12, mask as u32); w.bytes[t + 16] = far as u8;
    w.damage(r, 0);
    let keys: Vec<u32> = slots.iter().flatten().map(|s| s.0).chain([r.below(1000) as u32, 5]).collect(); let mut s = String::new();
    for k in &keys { write!(s, "{} ", or(table::find(&w, BASE + t, *k), |e| e.map_or("none".into(), |e| format!("{}={:x}", e.key, e.value)))).unwrap() }
    let mut n = 0; let mut seen = String::new();
    let end = table::visit(&w, BASE + t, |e| { n += 1; if n < 200 { write!(seen, "{}={:x},", e.key, e.value).unwrap() } if e.key == 77 { Err("stop") } else { Ok(()) } });
    write!(s, "{seen}{}", or(end, |()| ".".into())).unwrap();
    let mut numbers = vec![(BASE + t) as u64]; numbers.extend(keys.iter().map(|k| *k as u64));
    c.put(4, &w, &numbers, &[], s);
}

fn plans(r: &mut Random, c: &mut Cases) {
    let mut w = World { bytes: vec![], globals: vec![] }; let len = 64 + r.below(400) as usize; let at = w.room(len); for i in 0..len { w.bytes[at + i] = r.next() as u8 }
    let size = 32 + r.below(200) as usize; let (mut reads, mut checks, mut hints, mut expected) = (vec![], vec![], vec![], vec![]);
    let mut shadow = vec![0u8; size]; let mut numbers = vec![size as u64];
    for _ in 0..1 + r.below(8) {
        let n = r.below(20) as usize; let (far, wide) = (if r.one_in(4) { 30 } else { 0 }, if r.one_in(30) { 30 } else { 0 }); let from = r.below(len as u64 + far) as usize; let to = r.below(size as u64 + wide) as usize;
        let n = if r.one_in(8) { n } else { n.min(len.saturating_sub(from)).min(size.saturating_sub(to)) };
        reads.push(Read { address: if r.one_in(60) { 0 } else { BASE + from }, destination_offset: to, len: n });
        if from + n <= len && to + n <= size { shadow[to..to + n].copy_from_slice(&w.bytes[from..from + n]) }
        for _ in 0..r.below(3) { let k = r.below(9) as usize; let o = r.below((size - k) as u64) as usize; checks.push(Control { after_reads: match r.below(60) { 0 | 1 => 99, 2 => r.below(reads.len() as u64) as usize, _ => reads.len() }, offset: o, len: k, expected_offset: expected.len() }); expected.extend_from_slice(&shadow[o..o + k]); if r.one_in(8) && k > 0 { *expected.last_mut().unwrap() ^= 1 } }
        if r.one_in(3) { hints.push(match r.below(40) {
            0 => Hint { after_reads: r.below(reads.len() as u64 + 2) as usize, address: BASE, len: 8 },
            1 => Hint { after_reads: reads.len(), address: BASE, len: [(1 << 47) + 1, 1 << 48, 1 << 63, usize::MAX][r.below(4) as usize] },
            2 => Hint { after_reads: reads.len(), address: 0, len: r.below(2) as usize },
            _ => Hint { after_reads: reads.len(), address: BASE, len: 8 },
        }) }
    }
    numbers.push(reads.len() as u64); for x in &reads { numbers.extend([x.address as u64, x.destination_offset as u64, x.len as u64]) }
    numbers.push(checks.len() as u64); for x in &checks { numbers.extend([x.after_reads as u64, x.offset as u64, x.len as u64, x.expected_offset as u64]) }
    numbers.push(hints.len() as u64); for x in &hints { numbers.extend([x.after_reads as u64, x.address as u64, x.len as u64]) }
    let blob = expected.clone();
    let s = match PreparedPlan::try_new(reads, checks, expected, size).unwrap().and_then(|p| p.try_with_hints(hints).unwrap()) {
        None => "none".to_string(),
        Some(p) => {
            let mut out = vec![0xccu8; size]; let end = w.execute_read_plan(&p, &mut out);
            match end { Some(End::Complete) => format!("complete {}", hex(&out)), Some(End::ControlChanged { completed_reads }) => format!("changed {completed_reads} {}", hex(&out)), Some(End::ReadFailed { completed_reads }) => format!("unreadable {completed_reads}"), None => "short".into() }
        }
    };
    c.put(5, &w, &numbers, &[&blob], s);
}

const SPANS: [(usize, usize); 5] = [(0x00, 8), (0x0c, 4), (0x10, 16), (0x21, 1), (0x2a, 2)];
const FIELDS: [RecordField; 5] = packed_fields(SPANS);
const LAYOUT: RecordLayout<'static> = RecordLayout::new(&FIELDS, packed_stride(SPANS)).unwrap();
static MAP: [u16; 0x2c] = packed_map(SPANS);
fn rows(r: &mut Random, c: &mut Cases) {
    let mut w = World { bytes: vec![], globals: vec![] }; let len = 100 + r.below(900) as usize; let at = w.room(len); for i in 0..len { w.bytes[at + i] = r.next() as u8 }
    let pointers: Vec<usize> = (0..r.below(30)).map(|_| match r.below(14) { 0 => 0, 1 => usize::MAX - 10, 2 => BASE + len, _ => BASE + r.below(len as u64) as usize }).collect();
    let mut bytes = vec![0; pointers.len() * LAYOUT.stride()]; let mut whole = vec![false; pointers.len()];
    gather_records(&w, &pointers, &LAYOUT, &mut bytes, &mut whole); let mut s = String::new();
    for (row, p) in pointers.iter().enumerate() {
        let g = Gathered::row(&LAYOUT, &MAP, &bytes, &whole, row);
        write!(s, "{} {:x?} {:x?} {:x?} {:x?} {:x?} {:x?} | ", whole[row], g.get::<u64>(0), g.get::<i32>(0x0c), g.get::<u64>(0x18), g.get::<u8>(0x21), g.get::<u16>(0x2a), g.get::<u32>(0x1e)).unwrap();
        write!(s, "{:x?} ", if *p == 0 { None } else { p.checked_add(0x0c).and_then(|a| read::<i32>(&w, a)) }).unwrap();
    }
    c.put(6, &w, &pointers.iter().map(|p| *p as u64).collect::<Vec<_>>(), &[], s);
}

fn deployment(w: &impl Memory) -> Option<String> {
    let mut b: (Vec<Owned>, Vec<Owned>, Vec<dlc::Entry<Owned, Owned>>, Vec<dlc::Entry<Owned, Owned>>) = Default::default();
    b.0.resize(200, Default::default()); b.1.resize(200, Default::default()); b.2.resize(200, Default::default()); b.3.resize(200, Default::default());
    let o = dlc::prepare(w, 0, dlc::Buffers { dlc_filter_strings: &mut b.0, requested_mods: &mut b.1, dlcs: &mut b.2, mods: &mut b.3 });
    if [o.dlc_filter_strings, o.requested_mods, o.dlcs, o.mods].iter().any(|o| matches!(o, Outcome::Truncated { .. })) { return None }
    let show = |o: Outcome, rows: String| match o { Outcome::Unavailable { reason } => format!("!{reason} "), Outcome::Rows { len } => format!("{len}[{rows}] "), _ => unreachable!() };
    let strings = |v: &[Owned], o: Outcome| v[..o.len()].iter().map(|t| hex(t.as_bytes()) + ",").collect::<String>();
    let entries = |v: &[dlc::Entry<Owned, Owned>], o: Outcome| v[..o.len()].iter().map(|e| format!("{}:{}:{},", hex(e.name.as_bytes()), hex(e.descriptor.as_bytes()), e.reported_active)).collect::<String>();
    let mut s = show(o.dlc_filter_strings, strings(&b.0, o.dlc_filter_strings)) + &show(o.requested_mods, strings(&b.1, o.requested_mods)) + &show(o.dlcs, entries(&b.2, o.dlcs)) + &show(o.mods, entries(&b.3, o.mods));
    let mut m = vec![Owned::default(); 200]; let o = dlc::observe_search_path_owned(w, 0, &mut m, true); if matches!(o, Outcome::Truncated { .. }) { return None }
    s += &show(o, strings(&m, o));
    Some(s)
}
const CONTENT: usize = 0x20 + 0x298 + 8;
fn deployed(mut w: World, manager: usize, list: usize, withheld: u64, c: &mut Cases) {
    w.globals = vec![(dlc::SINGLETON_RVA.0, (BASE + manager) as u64), (dlc::SEARCH_PATH_RVA.0, (BASE + list) as u64)];
    let answer = match withheld { 1 => engine_sites::with_synthetic_withheld(dlc::SEARCH_PATH_RVA, || deployment(&w)), 2 => engine_sites::with_synthetic_withheld(dlc::SINGLETON_RVA, || deployment(&w)), _ => deployment(&w) };
    c.put(7, &w, &[withheld], &[], answer.expect("fits"));
}
fn deployments(r: &mut Random, c: &mut Cases) {
    let mut w = World { bytes: vec![], globals: vec![] }; let manager = w.room(0x100);
    let name = |r: &mut Random, i: u64| match r.below(4) { 0 => format!("mod/ugc_{i}.mod"), 1 => format!("dlc/dlc{i:03}_a_rather_long_name/dlc{i:03}.dlc"), _ => format!("mod/m{i}.mod") }.into_bytes();
    let requested: Vec<Vec<u8>> = (0..r.below(4)).map(|i| { let n = name(r, i); match r.below(4) { 0 => [b"C:\\u\\d\\".to_vec(), String::from_utf8(n).unwrap().replace('/', "\\").into_bytes()].concat(), 1 => n, 2 => [b"/home/x/".to_vec(), n].concat(), _ => [b"C:\\u/".to_vec(), n].concat() } }).collect();
    for (offset, texts) in [(0x50, vec![b"dlc_filter".to_vec(); r.below(3) as usize]), (0x68, requested)] {
        let data = w.room(texts.len() * 32 + 8); w.u64(manager + offset, (BASE + data) as u64); w.u32(manager + offset + 8, texts.len() as u32); w.u32(manager + offset + 12, texts.len() as u32);
        for (i, t) in texts.iter().enumerate() { w.text(data + i * 32, t) }
    }
    for offset in [0xa0, 0xb0] {
        let count = r.below(6) as usize; let (head, nodes) = tree(&mut w, r, count, CONTENT); w.u64(manager + offset, (BASE + head) as u64); w.u64(manager + offset + 8, match r.below(30) { 0 => count as u64 + 1, 1 => (count as u64).saturating_sub(1), _ => count as u64 });
        for (i, n) in nodes.iter().enumerate() { let v = n + 0x40; let d = name(r, i as u64); w.text(v + 0x48, &d); w.text(v + 8, format!("Name {i}").as_bytes()); w.bytes[v + 0x298] = r.below(3) as u8 }
    }
    let mounts: Vec<Vec<u8>> = (0..r.below(5)).map(|i| format!("C:/game/dlc/{i}{}/", "x".repeat(r.below(30) as usize)).into_bytes()).collect();
    let list = w.room(mounts.len() * 8 + 8); for (i, m) in mounts.iter().enumerate() { let at = w.room(m.len() + 1); w.bytes[at..at + m.len()].copy_from_slice(m); w.u64(list + i * 8, (BASE + at) as u64) }
    w.damage(r, 0);
    w.globals = vec![(dlc::SINGLETON_RVA.0, if r.one_in(20) { 0 } else { (BASE + manager) as u64 }), (dlc::SEARCH_PATH_RVA.0, if r.one_in(20) { 0 } else { (BASE + list) as u64 })];
    if let Some(s) = deployment(&w) { c.put(7, &w, &[0], &[], s) }
}

fn notations(r: &mut Random, c: &mut Cases) {
    const PARTS: [&str; 22] = ["\\\\?\\", "UNC\\", "C:", "F:", "/", "\\", "//", "game", "Hearts of Iron IV", "é", ".", "..", "\u{7f}", "\u{85}", "\u{9f}", "\u{a0}", "\0", "1:", "?", "x", "//?/", "//?/UNC/"];
    let path: String = (0..r.below(7)).map(|_| PARTS[r.below(22) as usize]).collect();
    c.put(8, &World { bytes: vec![], globals: vec![] }, &[], &[path.as_bytes()], dlc::mount_notation(&path).map_or("none".into(), |p| format!("some {}", hex(p.as_bytes()))));
}
use engine_native_parts::cair_wing_layout as wing;
const WING_SPANS: [(usize, usize); 8] = [(wing::POOL, 8), (wing::ELIGIBILITY_COUNTER, 8), (wing::PLANE_COUNT, 4), (wing::BASE_RANGE, 8), (wing::BASE_FUEL, 8), (wing::NAME, 32), (wing::COUNTRY_OVERRIDE, 8), (wing::RAID_REFERENCE, 8)];
const WING_FIELDS: [RecordField; 8] = packed_fields(WING_SPANS);
const WING_STRIDE: usize = packed_stride(WING_SPANS);
const WINGS: RecordLayout<'static> = RecordLayout::new(&WING_FIELDS, WING_STRIDE).unwrap();
const POSTERN_WINGS: RecordLayout<'static> = RecordLayout::new(&postern_fields(WING_FIELDS, wing::MAXIMUM_SPEED), WING_STRIDE).unwrap();
fn wings(r: &mut Random, c: &mut Cases) {
    let mut w = World { bytes: vec![], globals: vec![] }; let len = 0xa00 + r.below(0x400) as usize; let at = w.room(len); for i in 0..len { w.bytes[at + i] = r.next() as u8 }
    let pointers: Vec<usize> = (0..1 + r.below(4)).map(|_| match r.below(9) { 0 => 0, 1 => usize::MAX - 0x700, _ => BASE + r.below(0x300) as usize }).collect();
    let is_postern = r.one_in(2);
    let answer = || {
        let layout = if engine_sites::postern_1_20_2() { &POSTERN_WINGS } else { &WINGS };
        let mut bytes = vec![0; pointers.len() * WING_STRIDE]; let mut whole = vec![false; pointers.len()]; gather_records(&w, &pointers, layout, &mut bytes, &mut whole);
        let mut s = String::new();
        for (row, &p) in pointers.iter().enumerate() {
            if whole[row] {
                let b = &bytes[row * WING_STRIDE..]; let four = |at: usize| i32::from_le_bytes(b[at..at + 4].try_into().unwrap()); let eight = |at: usize| i64::from_le_bytes(b[at..at + 8].try_into().unwrap());
                write!(s, "{:x} {} {} {} {} {} {} {} {} {:x} ", eight(0), four(8), four(12), four(16), eight(20), eight(28), hex(&b[36..68]), four(68), four(72), eight(76)).unwrap();
            }
            let at = |offset: usize| p.checked_add(offset).filter(|_| p != 0);
            write!(s, "{:?} {:?} {:?} | ", at(engine_sites::after_strength(wing::BASE_FUEL)).and_then(|a| read::<i64>(&w, a)), at(engine_sites::after_strength(wing::EXILE_COUNTRY)).and_then(|a| read::<i32>(&w, a)), at(wing::BASE_RANGE).and_then(|a| read::<i64>(&w, a))).unwrap();
        }
        s
    };
    let s = if is_postern { engine_sites::with_postern_1_20_2(answer) } else { answer() };
    c.put(10, &w, &std::iter::once(is_postern as u64).chain(pointers.iter().map(|p| *p as u64)).collect::<Vec<_>>(), &[], s);
}
fn neighbours(r: &mut Random, c: &mut Cases) {
    let bytes: Vec<u8> = (0..engine_native_parts::province_neighbour::STRIDE).map(|_| r.next() as u8).collect();
    let n = engine_native_parts::province_neighbour::Record::decode(bytes[..].try_into().unwrap());
    c.put(9, &World { bytes: vec![], globals: vec![] }, &[], &[&bytes], format!("{} {} {} {} {} {}", n.id, n.crossing_kind, n.flag, n.distance, n.crossing[0], n.crossing[1]));
}

struct Pieces(Vec<(usize, Vec<u8>)>);
impl Memory for Pieces {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        let at = self.0.partition_point(|(from, _)| *from <= address);
        at != 0 && SliceMemory { base: self.0[at - 1].0, bytes: &self.0[at - 1].1 }.copy(address, to)
    }
}
fn traced(file: &[u8]) -> Pieces {
    let word = |at: usize| u64::from_le_bytes(file[at..at + 8].try_into().unwrap()) as usize; let (mut at, mut pieces) = (0, vec![]);
    while at < file.len() { let len = word(at + 8); pieces.push((word(at), file[at + 16..at + 16 + len].to_vec())); at += 16 + len }
    Pieces(pieces)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a[1] == "deploy" { std::fs::write(&a[3], deployment(&traced(&std::fs::read(&a[2]).unwrap())).expect("more than fits") + "\n").unwrap(); return }
    let count: usize = a[3].parse().unwrap();
    let mut r = Random(0x9e37_79b9_7f4a_7c15); let mut c = Cases { bytes: vec![], answers: String::new() };
    chains(&mut c);
    for _ in 0..count { lists(&mut r, &mut c); texts(&mut r, &mut c); trees(&mut r, &mut c); hashes(&mut r, &mut c); plans(&mut r, &mut c); rows(&mut r, &mut c); deployments(&mut r, &mut c); notations(&mut r, &mut c); neighbours(&mut r, &mut c); wings(&mut r, &mut c) }
    std::fs::write(&a[1], &c.bytes).unwrap(); std::fs::write(&a[2], &c.answers).unwrap();
    let refused = c.answers.lines().filter(|l| l.contains('!')).count(); println!("{} cases, {} with a refusal", c.answers.lines().count(), refused);
}
