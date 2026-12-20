use super::*;
use crate::executable_tables::elf;
use std::ops::Range;

mod ai;
mod air;
mod rules;

const CATEGORY_LOOKUP: Range<usize> = 0xc80b30..0xc80d80;
const CATEGORY_FALLBACK_TOKEN: u32 = 0xc80e16;
const FAMILY_LOOKUP: Range<usize> = 0x2798349..0x2798534;
const DESIGNER_GATE: Range<usize> = 0xc830a0..0xc830fc;
const MISSION_MASK: Range<usize> = 0x880c70..0x880db0;
const STAT_INDEX: Range<usize> = 0x143ca80..0x143cfe0;
const STAT_LABEL_LOAD: Range<usize> = 0x143c56b..0x143c572;
const STAT_POLARITY_LOAD: Range<usize> = 0x143c2e6..0x143c2ed;

pub(in crate::executable_tables) fn decode(
    file: &[u8],
    keywords: &KeywordTables,
    layout: elf::CodeLayout,
) -> AuxiliaryTables {
    let (equipment_categories, category_names) = category_tables(|| {
        let dispatch = Dispatch::native(file, layout.range(CATEGORY_LOOKUP))?;
        let empty = elf::word(file, layout.rva(CATEGORY_FALLBACK_TOKEN))?;
        categories_from(dispatch, Register::EDI, keywords, Some(empty))
    });
    AuxiliaryTables {
        equipment_categories,
        category_names,
        stat_metadata: part(STATS, || stats(file, keywords, layout)),
        ai_strategy_types: part(AI_STRATEGY_TYPES, || ai::ai_strategy_types(file, keywords)),
        missions: part(AI_MISSIONS, || ai::missions(file, keywords, layout)),
        equipment_missions: part(EQUIPMENT_MISSIONS, || {
            let dispatch = Dispatch::native(file, MISSION_MASK)?;
            equipment_missions_from(dispatch, Register::EDI, keywords)
        }),
        execution_types: part(AI_EXECUTION_TYPES, || {
            ai::execution_types(file, keywords, layout)
        }),
        order_types: part(AI_ORDER_TYPES, || ai::order_types(file, keywords)),
        selectors: part(AI_SELECTORS, || ai::selectors(file, keywords, layout)),
        rules: part(RULES, || rules::decode(file, keywords, layout)),
        air_graph_channels: part(AIR_GRAPH_CHANNELS, || air::channels(file, layout)),
        air_graph_colors: part(AIR_GRAPH_COLORS, || air::colors(file, layout)),
        air_graph_scale: part(AIR_GRAPH_SCALE, || air::scale(file, layout)),
        air_detection_override_prefix: part(AIR_DETECTION_PREFIX, || air::prefix(file, layout)),
        category_families: part(CATEGORY_FAMILIES, || families(file, keywords, layout)),
    }
}

fn word(file: &[u8], at: usize) -> io::Result<u32> {
    elf::word(
        file,
        u32::try_from(at).map_err(|_| invalid("invalid native table address"))?,
    )
}

fn native_code(file: &[u8], range: Range<usize>) -> io::Result<Vec<Instruction>> {
    let start = range.start as u64;
    let code = file
        .get(range)
        .ok_or_else(|| invalid("native initializer is missing"))?;
    let mut decoder = Decoder::with_ip(64, code, start, DecoderOptions::NONE);
    let mut instructions = Vec::new();
    while decoder.can_decode() {
        let instruction = decoder.decode();
        if instruction.is_invalid() {
            return Err(invalid(
                "native initializer contains an invalid instruction",
            ));
        }
        instructions.push(instruction);
    }
    Ok(instructions)
}

fn families(
    file: &[u8],
    keywords: &KeywordTables,
    layout: elf::CodeLayout,
) -> io::Result<CategoryFamilies> {
    let code = native_code(file, layout.range(FAMILY_LOOKUP))?;
    let mut cases = Vec::new();
    for pair in code.windows(2) {
        let [test, branch] = pair else { continue };
        if test.mnemonic() != Mnemonic::Cmp || test.op0_register() != Register::EAX {
            continue;
        }
        let address = match branch.mnemonic() {
            Mnemonic::Je => branch.near_branch_target(),
            Mnemonic::Jne => branch.next_ip(),
            _ => continue,
        };
        if let Some(load) = code.iter().find(|i| i.ip() == address)
            && load.code() == Code::Mov_r64_imm64
        {
            cases.push((immediate(test, 1)? as u32, load.immediate64()));
        }
    }
    let mut designers = Vec::new();
    for instruction in native_code(file, layout.range(DESIGNER_GATE))? {
        match instruction.code() {
            Code::Mov_r64_imm64 => designers.push(instruction.immediate64()),
            Code::Lea_r64_m if instruction.memory_base() == Register::RBX => {
                designers.push(instruction.memory_displacement64());
            }
            _ => {}
        }
    }
    checked_families(&cases, &designers, keywords)
}

fn stat_data(file: &[u8], range: Range<usize>) -> io::Result<u32> {
    let code = native_code(file, range)?;
    let [load] = code.as_slice() else {
        return Err(invalid("native stat table lookup differs"));
    };
    if load.mnemonic() != Mnemonic::Lea || !load.is_ip_rel_memory_operand() {
        return Err(invalid("native stat table address is missing"));
    }
    u32::try_from(load.ip_rel_memory_address())
        .map_err(|_| invalid("native stat metadata outside image"))
}

fn stats(
    file: &[u8],
    keywords: &KeywordTables,
    layout: elf::CodeLayout,
) -> io::Result<Vec<(&'static str, &'static str, bool)>> {
    let dispatch = Dispatch::native(file, layout.range(STAT_INDEX))?;
    let names = stat_names(dispatch, Register::EDI, keywords)?;
    if names.len() != MAX_STAT_COUNT {
        return Err(invalid("native stat count differs"));
    }
    let labels = stat_data(file, layout.range(STAT_LABEL_LOAD))?;
    let polarity =
        elf::bytes::<MAX_STAT_COUNT>(file, stat_data(file, layout.range(STAT_POLARITY_LOAD))?)?;
    let mut rows = Vec::with_capacity(names.len());
    for (index, name) in names {
        let index = index as usize;
        let entry = labels
            .checked_add(index as u32 * 8)
            .ok_or_else(|| invalid("native stat label table overflows"))?;
        let label = elf::string(file, elf::pointer(file, entry)?)?;
        let positive = match polarity.get(index) {
            Some(0) => false,
            Some(1) => true,
            _ => return Err(invalid("invalid native stat polarity")),
        };
        rows.push((name, leak_string(label), positive));
    }
    verify_digest(
        STATS,
        stat_text(&rows).as_bytes(),
        STAT_METADATA_DIGEST_1_20_2,
    )?;
    rows[MAX_STRENGTH_FACTOR_NATIVE..].rotate_left(1);
    Ok(rows)
}
