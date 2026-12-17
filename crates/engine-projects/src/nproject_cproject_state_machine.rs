
use engine_native_memory::memory::{RecordField, RecordLayout};
use crate::{
    nproject_cprototype_project_state as prototype,
    nproject_csimple_project_state as simple,
};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x02aa_8930);
pub const CURRENT_STATE: usize = 0x08;
pub const NOT_COMPLETED: usize = 0x10;
pub const PROTOTYPE_STATE: usize = 0x18;
pub const SIMPLE_STATE_1: usize = 0xe8;
pub const SIMPLE_STATE_2: usize = 0x168;
pub const SIMPLE_STATE_3: usize = 0x1e8;
pub const SIZE: usize = 0x268;

const STATES: [usize; 4] = [
    PROTOTYPE_STATE,
    SIMPLE_STATE_1,
    SIMPLE_STATE_2,
    SIMPLE_STATE_3,
];

const PROTOTYPE_TAIL: usize = prototype::ITERATIONS + 4 - prototype::STATE_ENUM;
const SIMPLE_1_TAIL: usize = SIMPLE_STATE_2 + 8 - (SIMPLE_STATE_1 + simple::STATE_ENUM);
const SIMPLE_2_TAIL: usize = SIMPLE_STATE_3 + 8 - (SIMPLE_STATE_2 + simple::STATE_ENUM);
const PROTOTYPE_ENUM: usize = PROTOTYPE_STATE + 8;
const PROTOTYPE_PROGRESS: usize =
    PROTOTYPE_ENUM + prototype::PROTOTYPE_PROGRESS - prototype::STATE_ENUM;
const PROTOTYPE_ITERATIONS: usize = PROTOTYPE_ENUM + prototype::ITERATIONS - prototype::STATE_ENUM;
const SIMPLE_1_VTABLE: usize = PROTOTYPE_ENUM + PROTOTYPE_TAIL;
const SIMPLE_1_ENUM: usize = SIMPLE_1_VTABLE + 8;
const SIMPLE_2_VTABLE: usize =
    SIMPLE_1_ENUM + SIMPLE_STATE_2 - (SIMPLE_STATE_1 + simple::STATE_ENUM);
const SIMPLE_2_ENUM: usize = SIMPLE_1_ENUM + SIMPLE_1_TAIL;
const SIMPLE_3_VTABLE: usize =
    SIMPLE_2_ENUM + SIMPLE_STATE_3 - (SIMPLE_STATE_2 + simple::STATE_ENUM);
const SIMPLE_3_ENUM: usize = SIMPLE_2_ENUM + SIMPLE_2_TAIL;
pub const FIELDS_SIZE: usize = SIMPLE_3_ENUM + 4;

pub const FIELDS: [RecordField; 6] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: PROTOTYPE_STATE + 8,
    },
    RecordField {
        source_offset: PROTOTYPE_STATE + prototype::STATE_ENUM,
        destination_offset: PROTOTYPE_ENUM,
        len: PROTOTYPE_TAIL,
    },
    RecordField {
        source_offset: SIMPLE_STATE_1,
        destination_offset: SIMPLE_1_VTABLE,
        len: 8,
    },
    RecordField {
        source_offset: SIMPLE_STATE_1 + simple::STATE_ENUM,
        destination_offset: SIMPLE_1_ENUM,
        len: SIMPLE_1_TAIL,
    },
    RecordField {
        source_offset: SIMPLE_STATE_2 + simple::STATE_ENUM,
        destination_offset: SIMPLE_2_ENUM,
        len: SIMPLE_2_TAIL,
    },
    RecordField {
        source_offset: SIMPLE_STATE_3 + simple::STATE_ENUM,
        destination_offset: SIMPLE_3_ENUM,
        len: 4,
    },
];
pub const LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&FIELDS, FIELDS_SIZE).expect("valid record layout");

pub const PHASE_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: simple::PHASE_PROGRESS,
    destination_offset: 0,
    len: simple::PHASE_TARGET + 4 - simple::PHASE_PROGRESS,
}];
pub const PHASE_SIZE: usize = PHASE_FIELDS[0].len;
pub const PHASE_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&PHASE_FIELDS, PHASE_SIZE).expect("valid record layout");

const _: () = assert!(
    CURRENT_STATE + 8 <= PROTOTYPE_STATE
        && NOT_COMPLETED < PROTOTYPE_STATE
        && prototype::STATE_ENUM == simple::STATE_ENUM
        && prototype::PHASE_PROGRESS == simple::PHASE_PROGRESS
        && prototype::PHASE_TARGET == simple::PHASE_TARGET
        && SIMPLE_2_VTABLE + 8 == SIMPLE_2_ENUM
        && SIMPLE_3_VTABLE + 8 == SIMPLE_3_ENUM
        && SIMPLE_STATE_3 + simple::STATE_ENUM + 4 <= SIZE
);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub current_offset: u32,
    pub state_enums: [u32; 4],
    pub not_completed: u8,
    pub phase_progress: i64,
    pub phase_target: i32,
    pub prototype_progress: i32,
    pub iterations: i32,
}

fn word(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

fn half(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

pub fn phase_source(pointer: usize, fields: &[u8; FIELDS_SIZE]) -> usize {
    let current = word(fields, CURRENT_STATE) as usize;
    match current.checked_sub(pointer) {
        Some(offset) if STATES.contains(&offset) => current,
        _ => pointer + PROTOTYPE_STATE,
    }
}

pub(crate) struct Decoder {
    machine_vtable: u64,
    prototype_vtable: u64,
    simple_vtable: u64,
}

impl Decoder {
    pub(crate) fn new(base: usize) -> Result<Self, &'static str> {
        let relocated = |rva| {
            engine_sites::at(base, rva)
                .map(|v| v as u64)
                .ok_or("module address overflow")
        };
        Ok(Self {
            machine_vtable: relocated(VTABLE_RVA)?,
            prototype_vtable: relocated(prototype::VTABLE_RVA)?,
            simple_vtable: relocated(simple::VTABLE_RVA)?,
        })
    }

    pub(crate) fn decode(
        &self,
        pointer: usize,
        fields: &[u8; FIELDS_SIZE],
        phase: &[u8; PHASE_SIZE],
    ) -> Result<State, &'static str> {
        if word(fields, 0) != self.machine_vtable {
            return Err("project state machine vtable mismatch");
        }
        let current = usize::try_from(word(fields, CURRENT_STATE))
            .map_err(|_| "project current state address overflow")?;
        let not_completed = fields[NOT_COMPLETED];
        if not_completed > 1 {
            return Err("project state completion flag invalid");
        }
        let current_offset = current
            .checked_sub(pointer)
            .ok_or("project current state outside machine")?;
        if !STATES.contains(&current_offset) {
            return Err("project current state outside machine");
        }
        let mut state = State {
            current_offset: current_offset as u32,
            not_completed,
            ..State::default()
        };
        for (index, (vtable, value)) in [
            (PROTOTYPE_STATE, PROTOTYPE_ENUM),
            (SIMPLE_1_VTABLE, SIMPLE_1_ENUM),
            (SIMPLE_2_VTABLE, SIMPLE_2_ENUM),
            (SIMPLE_3_VTABLE, SIMPLE_3_ENUM),
        ]
        .into_iter()
        .enumerate()
        {
            let expected = if index == 0 {
                self.prototype_vtable
            } else {
                self.simple_vtable
            };
            if word(fields, vtable) != expected {
                return Err("project inline state vtable mismatch");
            }
            state.state_enums[index] = half(fields, value);
        }
        state.phase_progress = word(phase, 0) as i64;
        state.phase_target = half(phase, simple::PHASE_TARGET - simple::PHASE_PROGRESS) as i32;
        state.prototype_progress = half(fields, PROTOTYPE_PROGRESS) as i32;
        state.iterations = half(fields, PROTOTYPE_ITERATIONS) as i32;
        Ok(state)
    }
}
