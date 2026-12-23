// Writes pkg/x86/names.blood: the registers, instruction names and memory sizes of iced-x86, in its order.
use iced_x86::*;
use std::fmt::Write;

fn cases(out: &mut String, names: &[String]) {
    for row in names.chunks(12) {
        writeln!(out, "    {},", row.join(", ")).unwrap();
    }
}

fn enumeration(out: &mut String, doc: &str, derives: &str, repr: &str, name: &str, names: &[String]) {
    writeln!(out, "\n/// {doc}\n@derive({derives})\n@repr({repr})\npub enum {name} {{").unwrap();
    cases(out, names);
    writeln!(out, "}}").unwrap();
}

fn array(out: &mut String, doc: &str, name: &str, kind: &str, items: &[String], per_row: usize) {
    writeln!(out, "\n/// {doc}\npriv const {name}: [{kind}; {}] = [", items.len()).unwrap();
    for row in items.chunks(per_row) {
        writeln!(out, "    {},", row.join(", ")).unwrap();
    }
    writeln!(out, "]").unwrap();
}

fn main() {
    let registers: Vec<Register> = Register::values().filter(|r| !format!("{r:?}").starts_with("DontUse")).collect();
    let mnemonics: Vec<Mnemonic> = Mnemonic::values().collect();
    let sizes: Vec<MemorySize> = MemorySize::values().collect();
    let debug = |x: &dyn std::fmt::Debug| format!("{x:?}");
    let mut out = String::from("// Made by apps/parity/X6/oracle/names.rs from iced-x86 1.22.0. Do not edit.\n");
    writeln!(out, "/// The names iced-x86 gives registers, instructions and memory operands, in its order.\nnamespace x86").unwrap();
    enumeration(&mut out, "A register, or `.None`.", "Copy, Eq, Ord, Hash, std.arena.Ordinal", "u8", "Register", &registers.iter().map(|r| debug(r)).collect::<Vec<_>>());
    enumeration(&mut out, "What an instruction does, whatever its operands are.", "Copy, Eq, std.arena.Ordinal", "u16", "Mnemonic", &mnemonics.iter().map(|m| debug(m)).collect::<Vec<_>>());
    enumeration(&mut out, "What a memory operand holds.", "Copy, Eq, std.arena.Ordinal", "u8", "MemorySize", &sizes.iter().map(|m| debug(m)).collect::<Vec<_>>());
    array(&mut out, "How many bytes each register holds.", "REGISTER_BYTES", "u16", &registers.iter().map(|r| r.size().to_string()).collect::<Vec<_>>(), 32);
    array(&mut out, "The place of each register among those of its kind.", "REGISTER_NUMBERS", "u8", &registers.iter().map(|r| r.number().to_string()).collect::<Vec<_>>(), 32);
    array(&mut out, "The registers by their place in `Register`.", "REGISTERS", "Register", &registers.iter().map(|r| format!(".{r:?}")).collect::<Vec<_>>(), 16);
    array(&mut out, "The register that holds each register.", "FULL_REGISTERS", "Register", &registers.iter().map(|r| format!(".{:?}", r.full_register())).collect::<Vec<_>>(), 16);
    array(&mut out, "How many bytes each memory operand holds.", "MEMORY_BYTES", "u16", &sizes.iter().map(|m| m.size().to_string()).collect::<Vec<_>>(), 32);
    array(&mut out, "The text of each mnemonic.", "MNEMONIC_NAMES", "str", &mnemonics.iter().map(|m| format!("{:?}", debug(m))).collect::<Vec<_>>(), 12);
    print!("{out}");
}
