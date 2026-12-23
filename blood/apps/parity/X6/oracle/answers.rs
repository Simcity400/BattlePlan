// The Rust side of the decoder's comparison: makes the inputs and writes what iced-x86 says about them.
//   answers cases OUT            every opcode in every context with random operands, 16 bytes a case: 15 bytes and how many of them count
//   answers noise OUT            bytes to decode at every place, half of them prefixes and escapes
//   answers section EXE OUT      the code section of a game build
//   answers functions EXE OUT    the extents of its functions, as pairs of u32 counted from the section's start
//   answers facts                what registers, sizes and mnemonics say about themselves, and the few codes with names
//   answers test                 the digests that pkg/x86/x86_tests.blood expects
//   answers hash|text cases|places FILE [FROM COUNT]
//   answers hash|text walk FILE EXTENTS
mod probe;
use iced_x86::*;
use probe::*;
use std::io::{BufWriter, Write};

pub const BASE: u64 = 0x1_4000_1000;
const CHUNK: usize = 1 << 20;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }
    fn one_in(&mut self, n: u64) -> bool {
        self.next() % n == 0
    }
}

fn cases(out: &mut impl Write) -> usize {
    let mut random = Random(20261224);
    let mut count = 0;
    let mut put = |random: &mut Random, space: Space, context: usize, opcode: u8, modrm: u8| {
        let (plain, end) = bytes(space, context, opcode, modrm, Extra { vvvv: 0, aaa: 0, sib: 0, high: false });
        let mut head = plain[..end].to_vec();
        let r = random.next();
        match space {
            Space::Legacy(_) => {
                // REX stands in front of the opcode and its escapes.
                let escapes = match space { Space::Legacy(0) => 1, Space::Legacy(1) => 2, _ => 3 };
                let at = head.len() - escapes;
                let has_rex = at > 0 && head[at - 1] & 0xf0 == 0x40;
                if has_rex { head[at - 1] |= r as u8 & 7 } else if r & 8 != 0 { head.insert(at, 0x40 | r as u8 & 7) }
            }
            Space::Vex(_) | Space::Xop(_) => {
                head[1] ^= (r as u8 & 7) << 5;
                if random.one_in(2) { head[2] ^= (r >> 8) as u8 & 0x78 }
            }
            Space::Evex(_) => {
                head[1] ^= (r as u8 & 15) << 4;
                if random.one_in(2) { head[2] ^= (r >> 8) as u8 & 0x78 }
                if random.one_in(2) { head[3] |= (r >> 16) as u8 & 7 }
                if random.one_in(4) { head[3] |= 0x80 }
                if random.one_in(4) { head[3] ^= 8 }
            }
            Space::Now => {}
        }
        if random.one_in(8) { head.insert(0, [0xf0, 0x26, 0x2e, 0x36, 0x3e, 0x64, 0x65, 0x48][(r >> 24) as usize & 7]) }
        head.push(modrm);
        while head.len() < 15 { head.push((random.next() >> 20) as u8) }
        // Small and round numbers come up more often in code than by chance.
        if random.one_in(4) { let at = end + 2; if at + 4 <= 15 { head[at + 1..at + 4].fill(0) } }
        head.truncate(15);
        head.push(if random.one_in(16) { (r >> 32) as u8 % 16 } else { 15 });
        out.write_all(&head).unwrap();
        count += 1;
    };
    for space in SPACES {
        for opcode in 0..=255u8 {
            for context in 0..space.contexts() {
                let known = (0..=255u8).any(|modrm| code(space, context, opcode, modrm).is_some());
                for modrm in 0..=255u8 {
                    for _ in 0..if known { 6 } else { usize::from(modrm % 32 == 5) } { put(&mut random, space, context, opcode, modrm) }
                }
            }
        }
    }
    count
}

fn noise(out: &mut impl Write) {
    let mut random = Random(77);
    let special = [0x66, 0x67, 0xf0, 0xf2, 0xf3, 0x26, 0x2e, 0x36, 0x3e, 0x64, 0x65, 0x0f, 0x38, 0x3a, 0xc4, 0xc5, 0x62, 0x8f, 0x48, 0x41, 0x44, 0x4c, 0x40, 0x4f, 0x90];
    for at in 0..96 << 20 {
        let r = random.next();
        let byte = if at >= 32 << 20 && r & 1 == 0 { special[(r >> 8) as usize % special.len()] } else { (r >> 40) as u8 };
        out.write_all(&[byte]).unwrap();
    }
}

fn u32_at(b: &[u8], at: usize) -> u32 { u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) }

/// The first executable section (file offset, size, address) and the address and size of the exception directory.
fn sections(b: &[u8]) -> ((usize, usize, u32), Vec<(u32, u32)>) {
    let pe = u32_at(b, 0x3c) as usize;
    let count = u16::from_le_bytes([b[pe + 6], b[pe + 7]]) as usize;
    let optional = pe + 24;
    let table = optional + u16::from_le_bytes([b[pe + 20], b[pe + 21]]) as usize;
    let rows: Vec<_> = (0..count).map(|n| table + n * 40).map(|at| (u32_at(b, at + 12), u32_at(b, at + 16), u32_at(b, at + 20), u32_at(b, at + 36))).collect();
    let text = rows.iter().find(|row| row.3 & 0x2000_0000 != 0).unwrap();
    let (exception, size) = (u32_at(b, optional + 112 + 24), u32_at(b, optional + 112 + 28));
    let holder = rows.iter().find(|row| exception >= row.0 && exception < row.0 + row.1).unwrap();
    let from = (holder.2 + exception - holder.0) as usize;
    let functions = (0..size as usize / 12).map(|n| (u32_at(b, from + n * 12), u32_at(b, from + n * 12 + 4))).filter(|f| f.0 >= text.0 && f.1 <= text.0 + text.1).map(|f| (f.0 - text.0, f.1 - text.0)).collect();
    ((text.2 as usize, text.1 as usize, text.0), functions)
}

fn mix(hash: u64, value: u64) -> u64 {
    let h = (hash ^ value).wrapping_mul(0x100_0000_01b3);
    h ^ h >> 32
}

fn written(access: OpAccess) -> bool {
    matches!(access, OpAccess::Write | OpAccess::CondWrite | OpAccess::ReadWrite | OpAccess::ReadCondWrite)
}

fn is_immediate(kind: OpKind) -> bool {
    kind >= OpKind::Immediate8 && kind <= OpKind::Immediate32to64
}

struct Told {
    numbers: Vec<u64>,
    registers: Vec<u64>,
    memory: Vec<[u64; 4]>,
}

fn told(decoder: &Decoder, i: &Instruction, factory: &mut InstructionInfoFactory) -> Told {
    if i.is_invalid() { return Told { numbers: vec![0], registers: vec![], memory: vec![] } }
    let mut n = vec![i.code() as u64, i.len() as u64, i.mnemonic() as u64, i.flow_control() as u64, i.op_count() as u64];
    n.extend((0..5).map(|k| i.op_kind(k) as u64));
    n.extend((0..5).map(|k| i.op_register(k) as u64));
    n.extend([i.memory_base() as u64, i.memory_index() as u64, i.memory_index_scale() as u64, i.segment_prefix() as u64, i.memory_displacement64(), i.memory_size() as u64, i.memory_size().size() as u64]);
    n.extend([i.near_branch_target(), i.is_ip_rel_memory_operand() as u64, i.ip_rel_memory_address(), i.immediate32() as u64, i.immediate64(), i.ip(), i.next_ip()]);
    n.extend((0..i.op_count()).map(|k| if is_immediate(i.op_kind(k)) { i.immediate(k) } else { 0 }));
    let c = decoder.get_constant_offsets(i);
    n.extend([c.displacement_offset() as u64, c.displacement_size() as u64, c.immediate_offset() as u64, c.immediate_size() as u64]);
    let used = factory.info(i);
    let mut registers: Vec<u64> = used.used_registers().iter().filter(|u| written(u.access())).map(|u| u.register().full_register() as u64).collect();
    registers.sort_unstable();
    registers.dedup();
    let mut memory: Vec<[u64; 4]> = used.used_memory().iter().filter(|u| written(u.access())).map(|u| [u.base() as u64, u.index() as u64, u.displacement(), u.memory_size() as u64]).collect();
    memory.sort_unstable();
    Told { numbers: n, registers, memory }
}

fn hash_of(told: &Told) -> u64 {
    let mut hash = told.numbers.iter().fold(0xcbf2_9ce4_8422_2325, |h, &v| mix(h, v));
    hash = mix(hash, told.registers.len() as u64);
    hash = told.registers.iter().fold(hash, |h, &v| mix(h, v));
    hash = mix(hash, told.memory.len() as u64);
    told.memory.iter().flatten().fold(hash, |h, &v| mix(h, v))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let create = |path: &str| BufWriter::with_capacity(1 << 20, std::fs::File::create(path).unwrap());
    match args[0].as_str() {
        "cases" => println!("{} cases", cases(&mut create(&args[1]))),
        "noise" => noise(&mut create(&args[1])),
        "section" => { let b = std::fs::read(&args[1]).unwrap(); let ((from, size, _), _) = sections(&b); std::fs::write(&args[2], &b[from..from + size]).unwrap(); println!("{size} bytes"); }
        "functions" => { let b = std::fs::read(&args[1]).unwrap(); let (_, f) = sections(&b); let mut out = create(&args[2]); for (a, z) in &f { out.write_all(&a.to_le_bytes()).unwrap(); out.write_all(&z.to_le_bytes()).unwrap(); } println!("{} functions", f.len()); }
        "facts" => facts(),
        "test" => test(),
        verb => run(verb == "text", &args[1], &args[2..]),
    }
}

/// The bytes that x86_tests.blood makes for an opcode of a space.
fn test_bytes(space: Space, opcode: u8, random: &mut Random) -> Vec<u8> {
    let (r, more, rest) = (random.next(), random.next(), random.next());
    let byte = |shift: u32| (r >> shift) as u8;
    // Most instructions want the fields for another register and for a mask empty.
    let is_plain = r & 1 == 0;
    let mut out = vec![];
    match space {
        Space::Legacy(map) => {
            for shift in [8, 16] {
                let prefix = [0, 0, 0, 0x66, 0xf3, 0xf2, 0x67, 0xf0][usize::from(byte(shift) & 7)];
                if prefix != 0 { out.push(prefix) }
            }
            if byte(24) & 1 != 0 { out.push(0x40 | byte(32) & 15) }
            out.extend([0x0f, [0, 0, 0x38, 0x3a][usize::from(map)]].iter().take([0, 1, 2, 2][usize::from(map)]));
        }
        Space::Vex(map) | Space::Xop(map) => out.extend([if matches!(space, Space::Vex(_)) { 0xc4 } else { 0x8f }, byte(8) & 0xe0 | map, if is_plain { byte(16) & 0x87 | 0x78 } else { byte(16) }]),
        Space::Evex(map) => out.extend([0x62, byte(8) & 0xf0 | map, if is_plain { byte(16) & 0x87 | 0x7c } else { byte(16) | 4 }, if is_plain { byte(24) & 0x70 | 8 } else { byte(24) }]),
        // The opcode stands behind the operands.
        Space::Now => { out.extend([0x0f, 0x0f, more as u8]); out.resize(15, opcode); return out; }
    }
    out.push(opcode);
    out.extend(more.to_le_bytes());
    out.extend(rest.to_le_bytes());
    out.truncate(15);
    out
}

/// One number for everything `told` says but where the instruction lies. The order of what is written doesn't count.
fn digest(told: &Told) -> u64 {
    let fold = |values: &[u64]| values.iter().fold(0xcbf2_9ce4_8422_2325, |h, &v| mix(h, v));
    let registers = told.registers.iter().fold(0u64, |sum, &r| sum.wrapping_add(fold(&[r])));
    let memory = told.memory.iter().fold(0u64, |sum, m| sum.wrapping_add(fold(m)));
    fold(&told.numbers).wrapping_add(registers).wrapping_add(memory)
}

fn test() {
    let mut factory = InstructionInfoFactory::new();
    for space in SPACES {
        let mut random = Random(1);
        let (mut sum, mut valid) = (0u64, 0);
        for n in 0..1 << 16 {
            let bytes = test_bytes(space, n as u8, &mut random);
            let mut decoder = Decoder::with_ip(64, &bytes, BASE, DecoderOptions::NONE);
            let i = decoder.decode();
            sum = mix(sum, digest(&told(&decoder, &i, &mut factory)));
            valid += usize::from(!i.is_invalid());
        }
        println!("(0x{sum:016x}, {valid})");
    }
    let mut sum = 0u64;
    for r in Register::values().filter(|r| !format!("{r:?}").starts_with("DontUse")) {
        for value in [r.size() as u64, r.number() as u64, r.full_register() as u64, r.is_gpr() as u64, r.is_gpr32() as u64, r.is_gpr64() as u64, r.is_xmm() as u64] { sum = mix(sum, value) }
    }
    for m in MemorySize::values() { sum = mix(sum, m.size() as u64) }
    for m in Mnemonic::values() { for byte in format!("{m:?} ").bytes() { sum = mix(sum, u64::from(byte)) } }
    println!("0x{sum:016x}");
}

fn facts() {
    for r in Register::values().filter(|r| !format!("{r:?}").starts_with("DontUse")) {
        println!("register {} {} {} {} {} {} {} {}", r as u32, r.size(), r.number(), r.full_register() as u32, r.is_gpr(), r.is_gpr32(), r.is_gpr64(), r.is_xmm());
    }
    for m in MemorySize::values() { println!("size {} {}", m as u32, m.size()); }
    for m in Mnemonic::values() { println!("mnemonic {} {m:?}", m as u32); }
    let moffs = [Code::Mov_AL_moffs8, Code::Mov_AX_moffs16, Code::Mov_EAX_moffs32, Code::Mov_RAX_moffs64, Code::Mov_moffs8_AL, Code::Mov_moffs16_AX, Code::Mov_moffs32_EAX, Code::Mov_moffs64_RAX];
    for byte in 0..=255u8 {
        let i = decode(&[0x48, byte, 5, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        println!("code {byte} {} {} {} {}", moffs.contains(&i.code()), i.code() == Code::Retnq, i.code() == Code::Mov_rm32_imm32, i.code() == Code::Mov_r64_imm64);
        let mut moved = i;
        moved.set_ip(0x1234_5678_9abc);
        if !i.is_invalid() { println!("moved {} {} {} {}", moved.ip(), moved.next_ip(), moved.near_branch_target(), moved.memory_displacement64()); }
    }
    println!("code c3 {} {}", decode(&[0xc3]).code() == Code::Retnq, decode(&[0xc7, 0, 1, 0, 0, 0]).code() == Code::Mov_rm32_imm32);
    let mut end = Instruction::new();
    end.set_code(Code::Retnq);
    end.set_ip(77);
    println!("return {} {} {} {} {} {:?}", end.mnemonic() as u32, end.flow_control() as u32, end.op_count(), end.len(), end.ip(), end.op0_register());
    // Walking code by position and address, over a place that isn't an instruction and up to the end.
    let code = [0x90, 0xc3, 0x74, 5, 0x48, 0x8d, 0x0d, 1, 0, 0, 0, 0x06, 0x90, 0xe8];
    let mut d = Decoder::with_ip(64, &code, 0x1000, DecoderOptions::NONE);
    for (position, ip) in [(4, 0x5000), (2, 0x1002), (0, 0), (13, 0x900d), (14, 0x900e)] {
        d.set_position(position).unwrap();
        d.set_ip(ip);
        let can = d.can_decode();
        let i = d.decode();
        println!("at {position} {can} {} {} {}", i.is_invalid(), if i.is_invalid() { 0 } else { i.memory_displacement64() }, if i.is_invalid() { 0 } else { i.next_ip() });
    }
}

fn run(as_text: bool, kind: &str, rest: &[String]) {
    let data = std::fs::read(&rest[0]).unwrap();
    let mut factory = InstructionInfoFactory::new();
    let mut out = BufWriter::new(std::io::stdout().lock());
    let (mut hash, mut in_chunk, mut valid, mut total) = (0u64, 0usize, 0usize, 0usize);
    let mut chunk = 0;
    let mut take = |label: usize, bytes: &[u8], ip: u64| {
        let mut decoder = Decoder::with_ip(64, bytes, ip, DecoderOptions::NONE);
        let i = decoder.decode();
        let told = told(&decoder, &i, &mut factory);
        if as_text {
            writeln!(out, "{label} {} {:?} {:?} {:?}", i.mnemonic() as u32, told.numbers, told.registers, told.memory.iter().flatten().collect::<Vec<_>>()).unwrap();
        }
        hash = mix(hash, hash_of(&told));
        valid += usize::from(!i.is_invalid());
        total += 1;
        in_chunk += 1;
        if in_chunk == CHUNK {
            if !as_text { writeln!(out, "{chunk} {hash:016x}").unwrap(); }
            chunk += 1;
            in_chunk = 0;
        }
        if i.is_invalid() { 0 } else { i.len() }
    };
    let number = |at: usize| rest.get(at).map(|t| t.parse::<usize>().unwrap());
    match kind {
        "cases" => for n in number(1).unwrap_or(0)..number(2).map_or(data.len() / 16, |count| number(1).unwrap() + count) {
            let case = &data[n * 16..n * 16 + 16];
            take(n, &case[..case[15] as usize], BASE + n as u64 * 16);
        },
        "places" => for at in number(1).unwrap_or(0)..number(2).map_or(data.len(), |count| number(1).unwrap() + count) {
            take(at, &data[at..data.len().min(at + 15)], BASE + at as u64);
        },
        _ => {
            let extents = std::fs::read(&rest[1]).unwrap();
            for row in extents.chunks_exact(8) {
                let (mut at, end) = (u32_at(row, 0) as usize, u32_at(row, 4) as usize);
                while at < end { let len = take(at, &data[at..end], BASE + at as u64); if len == 0 { break; } at += len; }
            }
        }
    }
    if !as_text { writeln!(out, "rest {hash:016x}\n{total} places, {valid} instructions").unwrap(); }
}
