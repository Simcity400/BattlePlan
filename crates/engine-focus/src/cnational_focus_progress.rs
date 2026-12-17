
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    msvc_string,
    read,
    read_slice,
    walk::Outcome,
};
use crate::{ccontinuous_national_focus, cnational_focus, cnational_focus_tree};
use engine_native::ccountry;
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x027b_7ad8);
pub const COUNTRY: usize = 0x08;
pub const CURRENT: usize = 0x10;
pub const CONTINUOUS: usize = 0x18;
pub const PROGRESS: usize = 0x38;
pub const COMPLETED_DATA: usize = 0x40;
pub const COMPLETED_COUNT: usize = 0x4c;
pub const COMPLETED_STRIDE: usize = 8;
pub const PAUSED: usize = 0xb0;

pub const DAILY_UPDATE_RVA: Rva = Rva(0x002e_8bd0);

pub const COMPLETED_RVA: Rva = Rva(0x002e_7d00);
pub const COMPLETED_SENTINEL: [u8; 16] = [
    0x4c, 0x89, 0x4c, 0x24, 0x20, 0x53, 0x55, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41,
];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TokenSpan {
    pub start: usize,
    pub len: usize,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub tree: Option<TokenSpan>,
    pub current: Option<TokenSpan>,
    pub continuous: Option<TokenSpan>,
    pub progress: i64,
    pub paused: u8,
    pub completed_count: i32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CompletedRow {
    pub country: u32,
    pub ordinal: u32,
    pub token: TokenSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusWalk {
    pub outcome: Outcome,
    pub completed_outcome: Outcome,
    pub bytes_len: usize,
    pub required_bytes: usize,
}

#[derive(Clone, Copy)]
struct Token {
    address: usize,
    len: usize,
}

struct Tokens<'a> {
    bytes: engine_native_memory::walk::Buffer<'a, u8>,
    len: usize,
    required: usize,
}

impl Tokens<'_> {
    fn account(&mut self, count: usize) -> Result<(), &'static str> {
        self.required = self
            .required
            .checked_add(count)
            .ok_or("focus token byte count overflow")?;
        self.bytes.ensure(self.required)?;
        Ok(())
    }

    fn fits(&self, count: usize) -> bool {
        count <= self.bytes.len() - self.len
    }

    fn copy(&mut self, memory: &impl Memory, token: Token) -> Result<TokenSpan, &'static str> {
        let span = TokenSpan {
            start: self.len,
            len: token.len,
        };
        if !read_slice(
            memory,
            token.address,
            &mut self.bytes[self.len..self.len + token.len],
        ) {
            return Err("focus token bytes unreadable");
        }
        self.len += token.len;
        Ok(span)
    }
}

const ROOT_FIELDS: [engine_native_memory::memory::RecordField; 6] = engine_native_memory::memory::packed_fields([
    (0, 8),
    (CURRENT, 16),
    (PROGRESS, 8),
    (PAUSED, 1),
    (COMPLETED_COUNT, 4),
    (COMPLETED_DATA, 16),
]);
const ROOT_LAYOUT: engine_native_memory::memory::RecordLayout<'static> =
    engine_native_memory::memory::RecordLayout::new(&ROOT_FIELDS, 53).unwrap();
const STRING_FIELDS: [engine_native_memory::memory::RecordField; 1] = engine_native_memory::memory::packed_fields([(0, 32)]);
const STRING_LAYOUT: engine_native_memory::memory::RecordLayout<'static> =
    engine_native_memory::memory::RecordLayout::new(&STRING_FIELDS, 32).unwrap();
const COMPLETED_FIELDS: [engine_native_memory::memory::RecordField; 1] =
    engine_native_memory::memory::packed_fields([(cnational_focus::TOKEN, 32)]);
const COMPLETED_LAYOUT: engine_native_memory::memory::RecordLayout<'static> =
    engine_native_memory::memory::RecordLayout::new(&COMPLETED_FIELDS, 32).unwrap();

pub fn count(memory: &impl Memory, base: usize, country: usize, country_id: u32) -> FocusWalk {
    walk_buffer(memory, base, country, country_id, engine_native_memory::walk::Buffer::Count, engine_native_memory::walk::Buffer::Count, engine_native_memory::walk::Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    country: usize,
    country_id: u32,
    rows: &mut Vec<Row>,
    completed: &mut Vec<CompletedRow>,
    tokens: &mut Vec<u8>,
) -> FocusWalk {
    walk_buffer(
        memory,
        base,
        country,
        country_id,
        engine_native_memory::walk::Buffer::Growing(rows),
        engine_native_memory::walk::Buffer::Growing(completed),
        engine_native_memory::walk::Buffer::Growing(tokens),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    country: usize,
    country_id: u32,
    mut rows: engine_native_memory::walk::Buffer<'_, Row>,
    mut completed: engine_native_memory::walk::Buffer<'_, CompletedRow>,
    tokens: engine_native_memory::walk::Buffer<'_, u8>,
) -> FocusWalk {
    let mut arena = Tokens {
        bytes: tokens,
        len: 0,
        required: 0,
    };
    let root = country
        .checked_add(ccountry::FOCUS_PROGRESS)
        .and_then(|at| read::<u64>(memory, at))
        .and_then(|value| usize::try_from(value).ok())
        .filter(|&value| value != 0);
    let roots = [root.unwrap_or(0)];
    let roots = &roots[..usize::from(root.is_some())];
    let root_batch = crate::governance_batch::Records::gather(
        memory,
        engine_native_memory::batch_fallback::Batch::GovernanceFocusProgress,
        engine_native_memory::memory::RecordSources::Pointers(roots),
        &ROOT_LAYOUT,
    );
    let batched = root_batch.view(memory);
    let memory = &batched;
    let result = match root {
        Some(root)
            if engine_sites::at(base, VTABLE_RVA)
                .is_some_and(|expected| read::<u64>(memory, root) == Some(expected as u64)) =>
        {
            let outcome = summary(memory, country, country_id, root, &mut rows, &mut arena)
                .unwrap_or_else(|reason| Outcome::Unavailable { reason });
            let saved_len = arena.len;
            let completed_outcome =
                completed_rows(memory, country_id, root, &mut completed, &mut arena)
                    .unwrap_or_else(|reason| Outcome::Unavailable { reason });
            if matches!(completed_outcome, Outcome::Unavailable { .. }) {
                arena.len = saved_len;
            }
            (outcome, completed_outcome)
        }
        Some(_) => {
            let outcome = Outcome::Unavailable {
                reason: "focus status vtable mismatch",
            };
            (outcome, outcome)
        }
        None => {
            let outcome = Outcome::Unavailable {
                reason: "focus status pointer unreadable or null",
            };
            (outcome, outcome)
        }
    };
    FocusWalk {
        outcome: result.0,
        completed_outcome: result.1,
        bytes_len: arena.len,
        required_bytes: arena.required,
    }
}

fn summary(
    memory: &impl Memory,
    country: usize,
    country_id: u32,
    root: usize,
    output: &mut engine_native_memory::walk::Buffer<'_, Row>,
    arena: &mut Tokens<'_>,
) -> Result<Outcome, &'static str> {
    let tree = read::<u64>(memory, at(country, ccountry::FOCUS_TREE)?)
        .ok_or("focus tree pointer unreadable")?;
    let mut selections = [0_u8; 16];
    let mut progress = [0_u8; 8];
    let mut paused = [0_u8; 1];
    let mut count = [0_u8; 4];
    if memory.copy_scattered(
        [
            at(root, CURRENT)?,
            at(root, PROGRESS)?,
            at(root, PAUSED)?,
            at(root, COMPLETED_COUNT)?,
        ],
        &mut [&mut selections, &mut progress, &mut paused, &mut count],
    ) != 4
    {
        return Err("focus summary fields unreadable");
    }
    let current = u64::from_le_bytes(selections[..8].try_into().unwrap());
    let continuous = u64::from_le_bytes(selections[8..].try_into().unwrap());
    let completed_count = i32::from_le_bytes(count);
    if completed_count < 0 {
        return Err("completed focus count is negative");
    }
    let mut strings = [0; 3];
    let mut string_count = 0;
    for (pointer, offset) in [
        (tree, cnational_focus_tree::TOKEN),
        (current, cnational_focus::TOKEN),
        (continuous, ccontinuous_national_focus::TOKEN),
    ] {
        if let Ok(pointer) = usize::try_from(pointer)
            && pointer != 0
            && let Some(string) = pointer.checked_add(offset)
        {
            strings[string_count] = string;
            string_count += 1;
        }
    }
    let batch = crate::governance_batch::Records::gather(
        memory,
        engine_native_memory::batch_fallback::Batch::GovernanceFocusDefinitions,
        engine_native_memory::memory::RecordSources::Pointers(&strings[..string_count]),
        &STRING_LAYOUT,
    );
    let batched = batch.view(memory);
    let memory = &batched;
    let definitions = [
        optional_token(memory, tree, cnational_focus_tree::TOKEN)?,
        optional_token(memory, current, cnational_focus::TOKEN)?,
        optional_token(memory, continuous, ccontinuous_national_focus::TOKEN)?,
    ];
    let required = definitions
        .iter()
        .flatten()
        .try_fold(0_usize, |sum, token| {
            sum.checked_add(token.len)
                .ok_or("focus summary token byte count overflow")
        })?;
    arena.account(required)?;
    output.ensure(1)?;
    if output.is_empty() || !arena.fits(required) {
        return Ok(Outcome::Truncated {
            len: 0,
            unread_rows: 1,
        });
    }
    let saved_len = arena.len;
    let mut spans = [None; 3];
    for (destination, source) in spans.iter_mut().zip(definitions) {
        if let Some(source) = source {
            match arena.copy(memory, source) {
                Ok(span) => *destination = Some(span),
                Err(reason) => {
                    arena.len = saved_len;
                    return Err(reason);
                }
            }
        }
    }
    output[0] = Row {
        country: country_id,
        tree: spans[0],
        current: spans[1],
        continuous: spans[2],
        progress: i64::from_le_bytes(progress),
        paused: paused[0],
        completed_count,
    };
    Ok(Outcome::Rows { len: 1 })
}

fn completed_rows(
    memory: &impl Memory,
    country_id: u32,
    root: usize,
    output: &mut engine_native_memory::walk::Buffer<'_, CompletedRow>,
    arena: &mut Tokens<'_>,
) -> Result<Outcome, &'static str> {
    let roster = Array::read(memory, at(root, COMPLETED_DATA)?, COMPLETED_STRIDE)
        .ok_or("completed focus roster unreadable or invalid")?;
    output.ensure(roster.count as usize)?;
    let admitted = output.len().min(roster.count as usize);
    let pointer_batch = crate::governance_batch::Records::gather(
        memory,
        engine_native_memory::batch_fallback::Batch::GovernanceFocusPointers,
        engine_native_memory::memory::RecordSources::Strided {
            base: roster.data,
            stride: COMPLETED_STRIDE,
            count: admitted,
        },
        &crate::governance_batch::POINTER_LAYOUT,
    );
    let targets = pointer_batch.targets(0);
    let definition_batch = crate::governance_batch::Records::gather(
        memory,
        engine_native_memory::batch_fallback::Batch::GovernanceFocusDefinitions,
        engine_native_memory::memory::RecordSources::Pointers(&targets),
        &COMPLETED_LAYOUT,
    );
    let pointers = pointer_batch.view(memory);
    let definitions = definition_batch.view(&pointers);
    let memory = &definitions;
    let mut len = 0;
    let mut unread_rows = 0;
    for ordinal in 0..roster.count {
        if len == output.len() {
            unread_rows = roster.count - ordinal;
            break;
        }
        let pointer = read::<u64>(memory, roster.element(ordinal, COMPLETED_STRIDE).unwrap())
            .ok_or("completed focus pointer unreadable")?;
        let token = optional_token(memory, pointer, cnational_focus::TOKEN)?
            .ok_or("completed focus pointer is null")?;
        arena.account(token.len)?;
        if !arena.fits(token.len) {
            unread_rows = roster.count - ordinal;
            break;
        }
        output[len] = CompletedRow {
            country: country_id,
            ordinal,
            token: arena.copy(memory, token)?,
        };
        len += 1;
    }
    Ok(if unread_rows == 0 {
        Outcome::Rows { len }
    } else {
        Outcome::Truncated { len, unread_rows }
    })
}

fn at(pointer: usize, offset: usize) -> Result<usize, &'static str> {
    pointer.checked_add(offset).ok_or("focus address overflow")
}

fn optional_token(
    memory: &impl Memory,
    pointer: u64,
    offset: usize,
) -> Result<Option<Token>, &'static str> {
    if pointer == 0 {
        return Ok(None);
    }
    let pointer = usize::try_from(pointer).map_err(|_| "focus pointer overflow")?;
    let string = at(pointer, offset)?;
    let header = read::<[u8; 32]>(memory, string).ok_or("focus token header unreadable")?;
    let length = u64::from_le_bytes(
        header[msvc_string::LENGTH..msvc_string::CAPACITY]
            .try_into()
            .unwrap(),
    );
    let capacity = u64::from_le_bytes(header[msvc_string::CAPACITY..].try_into().unwrap());
    if length > capacity || capacity < msvc_string::INLINE_CAPACITY {
        return Err("focus token header invalid");
    }
    let len = usize::try_from(length).map_err(|_| "focus token length overflow")?;
    let address = if capacity == msvc_string::INLINE_CAPACITY {
        string
    } else {
        usize::try_from(u64::from_le_bytes(header[..8].try_into().unwrap()))
            .map_err(|_| "focus token pointer overflow")?
    };
    if address == 0 || read::<u8>(memory, at(address, len)?) != Some(0) {
        return Err("focus token terminator unreadable or invalid");
    }
    Ok(Some(Token { address, len }))
}
