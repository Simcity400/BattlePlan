use super::super::{
    AI_STRATEGY_DIGEST_1_20_2, AI_STRATEGY_TYPES, Dispatch, KeywordTables, distinct_values,
    enum_projection_from, enum_text, immediate, invalid, keyword_runs, order_projection, sole,
    verify_digest,
};
use super::{elf, native_code};
use iced_x86::{Instruction, Mnemonic, Register};
use std::{io, ops::Range};

const STRATEGY_LOOKUP: Range<usize> = 0x854a50..0x855483;
const MISSION_LOOKUP: Range<usize> = 0xe5f260..0xe5f30a;
const EXECUTION_LOOKUP: Range<usize> = 0x22eb390..0x22eb3e8;
const ORDER_COMPARISONS: Range<usize> = 0x84be46..0x84be56;
const SELECTOR_LOOKUP: Range<usize> = 0xb5c0b9..0xb5c161;

type Rows = Vec<(&'static str, u32)>;

pub(super) fn ai_strategy_types(file: &[u8], keywords: &KeywordTables) -> io::Result<Rows> {
    let dispatch = Dispatch::native(file, STRATEGY_LOOKUP)?;
    let rows = enum_projection_from(dispatch, keywords, Register::ESI)?;
    verify_digest(
        AI_STRATEGY_TYPES,
        enum_text(&rows).as_bytes(),
        AI_STRATEGY_DIGEST_1_20_2,
    )?;
    Ok(rows)
}

pub(super) fn missions(
    file: &[u8],
    keywords: &KeywordTables,
    layout: elf::CodeLayout,
) -> io::Result<Rows> {
    let dispatch = Dispatch::native(file, layout.range(MISSION_LOOKUP))?;
    let rows = enum_projection_from(dispatch, keywords, Register::ESI)?;
    distinct_values(&rows)?;
    Ok(rows)
}

pub(super) fn execution_types(
    file: &[u8],
    keywords: &KeywordTables,
    layout: elf::CodeLayout,
) -> io::Result<Rows> {
    let mut dispatch = Dispatch::native(file, layout.range(EXECUTION_LOOKUP))?;
    let mut rows = Vec::new();
    for &(token, name) in &keywords.names {
        let result = dispatch.select(Register::EDI, token, false)?.result;
        match result >> 32 {
            1 => rows.push((name, result as u32)),
            0 => {}
            _ => return Err(invalid("invalid native execution type flag")),
        }
    }
    rows.sort_unstable_by_key(|row| row.0);
    distinct_values(&rows)?;
    Ok(rows)
}

pub(super) fn order_types(file: &[u8], keywords: &KeywordTables) -> io::Result<Rows> {
    let code = native_code(file, ORDER_COMPARISONS)?;
    let run = sole(keyword_runs(&code), "native order type comparisons")?;
    order_projection(keywords, &run)
}

pub(super) fn selectors(
    file: &[u8],
    keywords: &KeywordTables,
    layout: elf::CodeLayout,
) -> io::Result<Rows> {
    selector_rows(&native_code(file, layout.range(SELECTOR_LOOKUP))?, keywords)
}

fn selector_rows(code: &[Instruction], keywords: &KeywordTables) -> io::Result<Rows> {
    let Some(flag) = code.first() else {
        return Err(invalid("empty native AI selector reader"));
    };
    if flag.mnemonic() != Mnemonic::Or || flag.op0_register() != Register::ECX {
        return Err(invalid("native AI selector presence flag missing"));
    }
    let present = immediate(flag, 1)? as u32;
    let mut rows = Vec::new();
    for pair in code.windows(2) {
        let (test, branch) = (&pair[0], &pair[1]);
        if test.mnemonic() != Mnemonic::Cmp || test.op0_register() != Register::EAX {
            continue;
        }
        let target = match branch.mnemonic() {
            Mnemonic::Je => branch.near_branch_target(),
            Mnemonic::Jne => branch.next_ip(),
            Mnemonic::Jg | Mnemonic::Jle => continue,
            _ => return Err(invalid("unexpected native AI selector branch")),
        };
        let update = code
            .iter()
            .find(|i| i.ip() == target)
            .filter(|i| i.mnemonic() == Mnemonic::Or && i.op0_register() == Register::EBX)
            .ok_or_else(|| invalid("native AI selector comparison has no result"))?;
        let bits = immediate(update, 1)? as u32;
        let mask = bits & !present;
        if bits & present != present || !mask.is_power_of_two() {
            return Err(invalid("invalid native AI selector mask"));
        }
        let token = immediate(test, 1)? as u32;
        let name = keywords
            .name(token)
            .ok_or_else(|| invalid("missing native AI selector keyword"))?;
        rows.push((name, mask));
    }
    rows.sort_unstable_by_key(|row| row.0);
    distinct_values(&rows)?;
    Ok(rows)
}

#[test]
fn native_ai_selectors_follow_both_equality_paths_and_strip_the_presence_flag() {
    let keywords = KeywordTables::recorded(vec![(1, "first"), (2, "second")], vec![], None);
    let mut bytes = [
        0x83, 0xc9, 8, 0x83, 0xf8, 1, 0x74, 10, 0x83, 0xf8, 2, 0x75, 8, 0x83, 0xcb, 10, 0xeb, 3,
        0x83, 0xcb, 9,
    ];
    let read =
        |bytes: &[u8]| selector_rows(&native_code(bytes, 0..bytes.len()).unwrap(), &keywords);
    assert_eq!(read(&bytes).unwrap(), [("first", 1), ("second", 2)]);
    bytes[20] = 11;
    assert!(read(&bytes).is_err());
}
