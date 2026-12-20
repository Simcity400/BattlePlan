use super::*;

const RULE_INITIALIZERS: Range<usize> = 0x23ab2c3..0x23ac5fb;
const INLINE_LABEL: Range<usize> = 0x23ab2ad..0x23ab2b1;
const LABELS: Range<usize> = 0x3977b04..0x3977db5;
const RULE_COUNT: u32 = 0x23ac61b;
const RULE_STRIDE: u64 = 0x38;
const FLAGS_FROM_TOKEN: u64 = 8;
const DEFAULT_FROM_TOKEN: u64 = 10;
const RULE_DIGEST: &str = "1b72c6a717f7942fa0de6a3f12bec1986fa0c83c0246f634beed95fede545ac2";

fn definitions(code: &[Instruction]) -> io::Result<Vec<(u32, bool, bool)>> {
    let mut rows = Vec::new();
    let first = code
        .first()
        .ok_or_else(|| invalid("empty rule initializer"))?;
    let mut token_field = first.memory_displacement64();
    for (position, [token, flags, default]) in code.array_windows::<3>().enumerate() {
        if token.memory_base() != Register::RBP || token.memory_displacement64() != token_field {
            continue;
        }
        let packed = match token.code() {
            Code::Mov_rm64_imm32 if position == 0 => u64::from(token.immediate32()),
            Code::Mov_rm64_r64 if position != 0 && token.op1_register() == Register::RAX => {
                let load = &code[position - 1];
                if load.code() != Code::Mov_r64_imm64 || load.op0_register() != Register::RAX {
                    return Err(invalid("missing rule token and index"));
                }
                load.immediate64()
            }
            _ => return Err(invalid("unexpected rule token store")),
        };
        if packed >> 32 != rows.len() as u64
            || flags.code() != Code::Mov_rm16_imm16
            || flags.memory_base() != Register::RBP
            || flags.memory_displacement64() != token_field.wrapping_add(FLAGS_FROM_TOKEN)
            || default.code() != Code::Mov_rm8_imm8
            || default.memory_base() != Register::RBP
            || default.memory_displacement64() != token_field.wrapping_add(DEFAULT_FROM_TOKEN)
            || flags
                .immediate16()
                .to_le_bytes()
                .iter()
                .any(|&flag| flag > 1)
            || default.immediate8() > 1
        {
            return Err(invalid("inconsistent native rule index or flags"));
        }
        rows.push((
            packed as u32,
            default.immediate8() != 0,
            flags.immediate16() & 1 != 0,
        ));
        token_field = token_field.wrapping_add(RULE_STRIDE);
    }
    Ok(rows)
}

pub(super) fn decode(
    file: &[u8],
    keywords: &KeywordTables,
    layout: elf::CodeLayout,
) -> io::Result<Vec<(&'static str, &'static str, bool, bool)>> {
    let definitions = definitions(&native_code(file, layout.range(RULE_INITIALIZERS))?)?;
    let text = |range: Range<usize>| {
        file.get(range)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .ok_or_else(|| invalid("unreadable native rule labels"))
    };
    let mut labels = std::iter::once(text(layout.range(INLINE_LABEL))?)
        .chain(text(LABELS)?.split_terminator('\0'));
    let mut rows = Vec::new();
    for (token, default, fulfilled) in definitions {
        let name = keywords
            .name(token)
            .ok_or_else(|| invalid("unknown native rule keyword"))?;
        let label = labels
            .next()
            .ok_or_else(|| invalid("missing native rule label"))?;
        rows.push((name, label, default, fulfilled));
    }
    if labels.next().is_some() || rows.len() != elf::word(file, layout.rva(RULE_COUNT))? as usize {
        return Err(invalid("native rule and label counts differ"));
    }
    verify_digest(RULES, rule_text(&rows).as_bytes(), RULE_DIGEST)?;
    Ok(rows
        .into_iter()
        .map(|(name, label, default, fulfilled)| (name, leak_string(label), default, fulfilled))
        .collect())
}

#[test]
fn native_rule_defaults_and_fulfilment_are_independent() {
    let mut code = [
        0x48, 0xc7, 0x45, 0xb0, 7, 0, 0, 0, 0x66, 0xc7, 0x45, 0xb8, 0, 1, 0xc6, 0x45, 0xba, 1,
        0x48, 0xb8, 19, 0, 0, 0, 1, 0, 0, 0, 0x48, 0x89, 0x45, 0xe8, 0x66, 0xc7, 0x45, 0xf0, 1, 0,
        0xc6, 0x45, 0xf2, 0,
    ];
    let read = |bytes: &[u8]| definitions(&native_code(bytes, 0..bytes.len())?);
    assert_eq!(read(&code).unwrap(), [(7, true, false), (19, false, true)]);
    code[24] = 3;
    assert!(read(&code).is_err());
}
