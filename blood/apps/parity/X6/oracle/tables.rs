// Writes pkg/x86/tables.blood: what every opcode is, what its operands are and what it writes.
mod probe;
use iced_x86::*;
use probe::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

const BY_CONTEXT: u16 = 0x4000;
const BY_MODRM: u16 = 0x8000;
const BY_RM: u16 = 0xc000;

/// Rows of numbers, each kept once.
struct Rows {
    unit: usize,
    numbers: Vec<u16>,
    known: BTreeMap<Vec<u16>, u16>,
}

impl Rows {
    fn new(unit: usize) -> Self {
        Self { unit, numbers: Vec::new(), known: BTreeMap::new() }
    }

    /// The row itself if it says one thing throughout, otherwise where it lies, counted in units.
    fn node(&mut self, row: Vec<u16>, tag: u16) -> u16 {
        if row.iter().all(|&n| n == row[0]) {
            return row[0];
        }
        if let Some(&at) = self.known.get(&row) {
            return tag | at;
        }
        let at = (self.numbers.len() / self.unit) as u16;
        assert!(at < 0x4000 && self.numbers.len() % self.unit == 0);
        self.numbers.extend(&row);
        self.known.insert(row, at);
        tag | at
    }
}

fn written(access: OpAccess) -> bool {
    matches!(access, OpAccess::Write | OpAccess::CondWrite | OpAccess::ReadWrite | OpAccess::ReadCondWrite)
}

/// Where an operand comes from, and the first register of its kind or the fixed register.
fn operand(kind: OpCodeOperandKind) -> (&'static str, &'static str) {
    use OpCodeOperandKind::*;
    match kind {
        None => ("None", "None"),
        mem_offs => ("Offset", "None"),
        mem | mem_mpx | mem_mib => ("Rm", "None"),
        mem_vsib32x | mem_vsib64x => ("Vsib", "XMM0"),
        mem_vsib32y | mem_vsib64y => ("Vsib", "YMM0"),
        mem_vsib32z | mem_vsib64z => ("Vsib", "ZMM0"),
        sibmem => ("Sibmem", "None"),
        r8_or_mem => ("Rm", "AL"),
        r16_or_mem => ("Rm", "AX"),
        r32_or_mem | r32_or_mem_mpx => ("Rm", "EAX"),
        r64_or_mem | r64_or_mem_mpx => ("Rm", "RAX"),
        mm_or_mem => ("Rm", "MM0"),
        xmm_or_mem => ("Rm", "XMM0"),
        ymm_or_mem => ("Rm", "YMM0"),
        zmm_or_mem => ("Rm", "ZMM0"),
        k_or_mem => ("Rm", "K0"),
        r16_rm => ("RmRegister", "AX"),
        r32_rm => ("RmRegister", "EAX"),
        r64_rm => ("RmRegister", "RAX"),
        mm_rm => ("RmRegister", "MM0"),
        xmm_rm => ("RmRegister", "XMM0"),
        ymm_rm => ("RmRegister", "YMM0"),
        zmm_rm => ("RmRegister", "ZMM0"),
        k_rm => ("RmRegister", "K0"),
        tmm_rm => ("RmRegister", "TMM0"),
        r8_reg => ("Reg", "AL"),
        r16_reg | r16_reg_mem => ("Reg", "AX"),
        r32_reg | r32_reg_mem => ("Reg", "EAX"),
        r64_reg | r64_reg_mem => ("Reg", "RAX"),
        seg_reg => ("Reg", "ES"),
        k_reg => ("Reg", "K0"),
        kp1_reg => ("RegPair", "K0"),
        mm_reg => ("Reg", "MM0"),
        xmm_reg => ("Reg", "XMM0"),
        ymm_reg => ("Reg", "YMM0"),
        zmm_reg => ("Reg", "ZMM0"),
        cr_reg => ("Reg", "CR0"),
        dr_reg => ("Reg", "DR0"),
        tmm_reg => ("Reg", "TMM0"),
        r8_opcode => ("Opcode", "AL"),
        r16_opcode => ("Opcode", "AX"),
        r32_opcode => ("Opcode", "EAX"),
        r64_opcode => ("Opcode", "RAX"),
        r32_vvvv => ("Vvvv", "EAX"),
        r64_vvvv => ("Vvvv", "RAX"),
        k_vvvv => ("Vvvv", "K0"),
        xmm_vvvv | xmmp3_vvvv => ("Vvvv", "XMM0"),
        ymm_vvvv => ("Vvvv", "YMM0"),
        zmm_vvvv | zmmp3_vvvv => ("Vvvv", "ZMM0"),
        tmm_vvvv => ("Vvvv", "TMM0"),
        xmm_is4 | xmm_is5 => ("HighNibble", "XMM0"),
        ymm_is4 | ymm_is5 => ("HighNibble", "YMM0"),
        fs => ("Fixed", "FS"),
        gs => ("Fixed", "GS"),
        al => ("Fixed", "AL"),
        cl => ("Fixed", "CL"),
        ax => ("Fixed", "AX"),
        dx => ("Fixed", "DX"),
        eax => ("Fixed", "EAX"),
        rax => ("Fixed", "RAX"),
        st0 => ("Fixed", "ST0"),
        sti_opcode => ("RmRegister", "ST0"),
        imm4_m2z => ("LowNibble", "None"),
        imm8 => ("Imm8", "None"),
        imm8_const_1 => ("One", "None"),
        imm8sex16 => ("Imm8to16", "None"),
        imm8sex32 => ("Imm8to32", "None"),
        imm8sex64 => ("Imm8to64", "None"),
        imm16 => ("Imm16", "None"),
        imm32 => ("Imm32", "None"),
        imm32sex64 => ("Imm32to64", "None"),
        imm64 => ("Imm64", "None"),
        seg_rSI => ("SegRsi", "None"),
        es_rDI => ("EsRdi", "None"),
        seg_rDI => ("SegRdi", "None"),
        seg_rBX_al => ("Table", "None"),
        br64_1 => ("Branch8", "None"),
        br64_4 => ("Branch32", "None"),
        xbegin_2 => ("Xbegin16", "None"),
        xbegin_4 => ("Xbegin32", "None"),
        other => panic!("no 64-bit code has {other:?}"),
    }
}

/// What a code writes beyond its operands: registers, then memory. Works them out from samples of the code.
fn beyond(code: Code, samples: &[Vec<u8>], factory: &mut InstructionInfoFactory) -> (u32, Vec<Register>, String, bool) {
    let info = code.op_code();
    let kinds = info.op_kinds();
    let pair = kinds.contains(&OpCodeOperandKind::kp1_reg);
    let (mut mask, mut all, mut memory) = (None, BTreeSet::new(), BTreeSet::new());
    let mut seen = Vec::new();
    for bytes in samples {
        let i = decode(bytes);
        let details = factory.info(&i);
        let mut own = BTreeSet::new();
        let mut operands = 0;
        for n in 0..i.op_count() {
            if written(details.op_access(n)) {
                operands |= 1 << n;
                if i.op_kind(n) == OpKind::Register {
                    let register = i.op_register(n).full_register();
                    own.insert(register);
                    if pair && n == 0 { own.insert(Register::K0 + (register.number() as u32 ^ 1)); }
                }
            }
        }
        if info.is_op_mask_read_write() { own.insert(i.op_mask()); }
        assert_eq!(*mask.get_or_insert(operands), operands, "{code:?}");
        let extra: BTreeSet<Register> = details.used_registers().iter().filter(|u| written(u.access())).map(|u| u.register().full_register()).filter(|r| !own.contains(r)).collect();
        all.extend(&extra);
        seen.push((own, extra, i.has_rep_prefix() || i.has_repne_prefix()));
        // The operand itself is one of them unless its access is none.
        for used in details.used_memory().iter().filter(|u| written(u.access())) {
            let relative = i.is_ip_rel_memory_operand() && used.base() == Register::None;
            let itself = i.op_kinds().any(|k| k == OpKind::Memory) && used.memory_size() == i.memory_size() && used.displacement() == i.memory_displacement64() && (relative || used.base() == i.memory_base() && used.index() == i.memory_index());
            if itself { continue; }
            memory.insert(format!("{:?} {} {:?}", used.base(), used.displacement() as i64, used.memory_size()));
        }
    }
    let string = kinds.iter().any(|k| matches!(k, OpCodeOperandKind::seg_rSI | OpCodeOperandKind::es_rDI)) || matches!(code, Code::Xstore_32 | Code::Xstore_64);
    if string { all.remove(&Register::RCX); }
    for (own, extra, repeated) in &seen {
        let mut expected: BTreeSet<Register> = all.iter().filter(|r| !own.contains(r)).copied().collect();
        if string && *repeated { expected.insert(Register::RCX); }
        assert_eq!(&expected, extra, "{code:?}");
    }
    let destination = kinds.iter().any(|k| matches!(k, OpCodeOperandKind::es_rDI | OpCodeOperandKind::seg_rDI));
    let list: Vec<&str> = memory.iter().map(String::as_str).collect();
    let rule = match (code, &list[..]) {
        (Code::Enterw_imm16_imm8, _) => ".Enter(.UInt16)".into(),
        (Code::Enterq_imm16_imm8, _) => ".Enter(.UInt64)".into(),
        (Code::Pop_rm16 | Code::Pop_rm64, _) => ".PopTo".into(),
        (_, _) if kinds.contains(&OpCodeOperandKind::sibmem) => ".None".into(),
        (_, _) if kinds.iter().any(|k| matches!(k, OpCodeOperandKind::r32_reg_mem | OpCodeOperandKind::r64_reg_mem)) => ".AtFirst".into(),
        (_, []) => ".None".into(),
        (_, _) if destination && mask != Some(0) => ".None".into(),
        (_, ["RSP -8 UInt64"]) => ".Push { times: 1, memory_size: .UInt64 }".into(),
        (_, ["RSP -2 UInt16"]) => ".Push { times: 1, memory_size: .UInt16 }".into(),
        (_, ["RSP -16 UInt64", "RSP -8 UInt64"]) => ".Push { times: 2, memory_size: .UInt64 }".into(),
        (_, ["RSP -4 UInt32", "RSP -8 UInt32"]) => ".Push { times: 2, memory_size: .UInt32 }".into(),
        (_, ["RSP -2 UInt16", "RSP -4 UInt16"]) => ".Push { times: 2, memory_size: .UInt16 }".into(),
        (_, [one]) if one.ends_with(" 0 Unknown") => format!(".At(.{})", one.split(' ').next().unwrap()),
        (_, [one, two]) if one.ends_with(" 0 Unknown") && two.ends_with(" 0 Unknown") => format!(".AtBoth {{ first: .{}, second: .{} }}", one.split(' ').next().unwrap(), two.split(' ').next().unwrap()),
        (_, other) => panic!("{code:?} writes {other:?}"),
    };
    (mask.unwrap(), all.into_iter().collect(), rule, string)
}

fn numbers(out: &mut String, doc: &str, name: &str, items: &[u16]) {
    writeln!(out, "\n/// {doc}\npriv const {name}: [u16; {}] = [", items.len()).unwrap();
    for row in items.chunks(32) {
        writeln!(out, "    {},", row.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")).unwrap();
    }
    writeln!(out, "]").unwrap();
}

fn array(out: &mut String, doc: &str, name: &str, kind: &str, items: &[String], per_row: usize) {
    writeln!(out, "\n/// {doc}\npriv const {name}: [{kind}; {}] = [", items.len()).unwrap();
    for row in items.chunks(per_row) {
        writeln!(out, "    {},", row.join(", ")).unwrap();
    }
    writeln!(out, "]").unwrap();
}

/// The place of `item` in `list`, which it joins if it is new.
fn place(list: &mut Vec<String>, item: String) -> usize {
    list.iter().position(|known| *known == item).unwrap_or_else(|| { list.push(item); list.len() - 1 })
}

fn main() {
    let (mut contexts, mut modrms, mut rms) = (Rows::new(8), Rows::new(16), Rows::new(8));
    let mut opcodes = Vec::new();
    let mut samples: BTreeMap<Code, Vec<Vec<u8>>> = BTreeMap::new();
    let mut takes_modrm = BTreeMap::new();
    let mut in_memory: BTreeMap<(Code, bool), Vec<u8>> = BTreeMap::new();
    let mut find = |space: Space, context: usize, opcode: u8, modrm: u8| -> u16 {
        let Some(found) = code(space, context, opcode, modrm) else { return 0 };
        if modrm < 0xc0 && matches!(space, Space::Evex(_)) && !in_memory.contains_key(&(found, context & 32 != 0)) {
            for aaa in 0..2 {
                let bytes = bytes(space, context, opcode, modrm, Extra { vvvv: 0, aaa, sib: 0x38, high: false }).0;
                let i = decode(&bytes);
                if i.code() == found { in_memory.insert((found, i.is_broadcast()), bytes); }
            }
        }
        let list = samples.entry(found).or_default();
        if list.len() < 600 || modrm >= 0xc0 && !takes_modrm.contains_key(&found) {
            for extra in [Extra { vvvv: 0, aaa: 0, sib: 0x38, high: false }, Extra { vvvv: 0, aaa: 1, sib: 0x38, high: false }, Extra { vvvv: 4, aaa: 1, sib: 0x18, high: false }, Extra { vvvv: 5, aaa: 0, sib: 0x18, high: false }] {
                let (bytes, end) = bytes(space, context, opcode, modrm, extra);
                let i = decode(&bytes);
                if i.code() != found { continue; }
                if modrm >= 0xc0 && space != Space::Now {
                    let constants: usize = found.op_code().op_kinds().iter().map(|&kind| match operand(kind).0 {
                        "Imm8" | "Imm8to16" | "Imm8to32" | "Imm8to64" | "HighNibble" | "Branch8" => 1,
                        "Imm16" | "Xbegin16" => 2,
                        "Imm32" | "Imm32to64" | "Branch32" | "Xbegin32" => 4,
                        "Imm64" => 8,
                        "Offset" => if legacy_bits(context).1 { 4 } else { 8 },
                        _ => 0,
                    }).sum();
                    let rest = i.len() - end - constants;
                    assert!(rest <= 1, "{found:?}");
                    assert_eq!(*takes_modrm.entry(found).or_insert(rest == 1), rest == 1, "{found:?}");
                }
                list.push(bytes);
            }
        }
        found as u16
    };
    for space in SPACES {
        for opcode in 0..=255u8 {
            let mut by_context = Vec::new();
            for context in 0..space.contexts() {
                let mut row = Vec::new();
                for reg in 0..8u8 {
                    let found: BTreeSet<u16> = (0..192u8).filter(|m| m >> 3 & 7 == reg).map(|m| find(space, context, opcode, m)).filter(|&code| code != 0).collect();
                    assert!(found.len() <= 1);
                    row.push(found.into_iter().next().unwrap_or(0));
                }
                for reg in 0..8u8 {
                    row.push(rms.node((0..8u8).map(|rm| find(space, context, opcode, 0xc0 | reg << 3 | rm)).collect(), BY_RM));
                }
                by_context.push(modrms.node(row, BY_MODRM));
            }
            opcodes.push(contexts.node(by_context, BY_CONTEXT));
        }
    }

    let mut factory = InstructionInfoFactory::new();
    let (mut shapes, mut operands, mut implied) = (vec![String::new()], Vec::new(), Vec::new());
    let mut registers: Vec<Register> = Vec::new();
    let mut starts: BTreeMap<Vec<Register>, usize> = BTreeMap::new();
    let (mut shape_of, mut mnemonics) = (Vec::new(), Vec::new());
    let nothing = place(&mut operands, "[NONE, NONE, NONE, NONE, NONE]".into());
    let harmless = place(&mut implied, "Implied { first: 0, count: 0, memory: .None }".into());
    shapes[0] = format!("Shape {{ operands: {nothing}, count: 0, flow: .Exception, memory: .Unknown, broadcast: .Unknown, unit: 1, broadcast_unit: 1, rules: 0, written: 0, implied: {harmless} }}");
    for code in Code::values() {
        mnemonics.push(format!(".{:?}", code.mnemonic()));
        let Some(list) = samples.get(&code) else {
            shape_of.push(0);
            continue;
        };
        let info = code.op_code();
        let mut row: Vec<String> = info.op_kinds().iter().map(|&kind| { let (from, bank) = operand(kind); format!("o(.{from}, .{bank})") }).collect();
        let count = row.len();
        row.resize(5, "NONE".into());
        let row = place(&mut operands, format!("[{}]", row.join(", ")));
        let (written, more, memory, string) = beyond(code, list, &mut factory);
        let first = *starts.entry(more.clone()).or_insert_with(|| { registers.extend(&more); registers.len() - more.len() });
        let implied = place(&mut implied, format!("Implied {{ first: {}, count: {}, memory: {memory} }}", if more.is_empty() { 0 } else { first }, more.len()));
        let mut rules = Vec::new();
        for (holds, name) in [
            (takes_modrm.get(&code).copied().unwrap_or(true /* it only takes memory */), "HAS_MODRM"),
            (info.can_use_lock_prefix(), "LOCKS"),
            (info.can_use_op_mask_register(), "MASKS"),
            (info.require_op_mask_register(), "NEEDS_MASK"),
            (info.can_use_zeroing_masking(), "ZEROES"),
            (info.requires_unique_reg_nums(), "ALL_DIFFER"),
            (info.requires_unique_dest_reg_num(), "FIRST_DIFFERS"),
            (info.is_op_mask_read_write(), "WRITES_MASK"),
            (info.op_kinds().iter().any(|&kind| matches!(operand(kind).0, "Rm" | "Vsib" | "Sibmem")), "HAS_MEMORY"),
            (string, "REPEATS"),
        ] {
            if holds { rules.push(name); }
        }
        let broadcast = if info.can_broadcast() { info.broadcast_memory_size() } else { MemorySize::Unknown };
        let scale = |b: bool| -> u32 {
            // The byte displacement of EVEX counts in units of the operand: read the unit off a sample.
            let Some(bytes) = in_memory.get(&(code, b)) else { return 1 };
            let mut bytes = bytes.clone();
            bytes[5] = bytes[5] & 0x3f | 0x40;
            let at = if bytes[5] & 7 == 4 { 7 } else { 6 };
            bytes[at] = 1;
            let i = decode(&bytes);
            assert_eq!(i.code(), code);
            i.memory_displacement64() as u32
        };
        shape_of.push(place(&mut shapes, format!(
            "Shape {{ operands: {row}, count: {count}, flow: .{:?}, memory: .{:?}, broadcast: .{broadcast:?}, unit: {}, broadcast_unit: {}, rules: {}, written: {written}, implied: {implied} }}",
            info.flow(), info.memory_size(), scale(false), scale(true), if rules.is_empty() { "0".into() } else { rules.join(" | ") },
        )) as u16);
    }

    let mut out = String::from("// Made by apps/parity/X6/oracle/tables.rs from iced-x86 1.22.0. Do not edit.\n/// What every opcode is in 64-bit code. `shape.blood` says how to read it.\nnamespace x86\n");
    numbers(&mut out, "For each space of 256 opcodes what each of them is: a code, 0 for none, or a row of the next tables.", "OPCODES", &opcodes);
    numbers(&mut out, "Rows with one answer for each context.", "BY_CONTEXT", &contexts.numbers);
    numbers(&mut out, "Rows of 16: by the middle bits of ModRM for a memory operand, then for a register.", "BY_MODRM", &modrms.numbers);
    numbers(&mut out, "Rows of 8, by the low bits of ModRM.", "BY_RM", &rms.numbers);
    array(&mut out, "The mnemonic of each code.", "MNEMONICS", "Mnemonic", &mnemonics, 12);
    numbers(&mut out, "Which shape each code has.", "SHAPE_OF", &shape_of);
    array(&mut out, "What codes have in common.", "SHAPES", "Shape", &shapes, 1);
    array(&mut out, "Operand lists.", "OPERANDS", "[Operand; 5]", &operands, 1);
    array(&mut out, "What is written beyond the operands.", "IMPLIED", "Implied", &implied, 1);
    array(&mut out, "Registers of `IMPLIED`.", "IMPLIED_REGISTERS", "Register", &registers.iter().map(|r| format!(".{r:?}")).collect::<Vec<_>>(), 16);
    let codes = [("RETNQ", Code::Retnq, "`ret`"), ("MOV_RM32_IMM32", Code::Mov_rm32_imm32, "`mov dword [..], 5`"), ("MOV_R64_IMM64", Code::Mov_r64_imm64, "`mov rax, 0x123456789abcdef0`")];
    out.push('\n');
    for (name, code, doc) in codes {
        writeln!(out, "/// {doc}\npub const Code.{name}: Code = Code {{ at: {} }}", code as u16).unwrap();
    }
    writeln!(out, "priv const FIRST_MOFFS: u16 = {}\npriv const LAST_MOFFS: u16 = {}", Code::Mov_AL_moffs8 as u16, Code::Mov_moffs64_RAX as u16).unwrap();
    print!("{out}");
    eprintln!("contexts {} modrms {} rms {} shapes {} operands {} implied {} registers {}", contexts.numbers.len(), modrms.numbers.len(), rms.numbers.len(), shapes.len(), operands.len(), implied.len(), registers.len());
}

trait Flow {
    fn flow(&self) -> FlowControl;
}

impl Flow for OpCodeInfo {
    fn flow(&self) -> FlowControl {
        self.code().flow_control()
    }
}
